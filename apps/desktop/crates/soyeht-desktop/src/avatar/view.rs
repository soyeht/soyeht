//! The avatar's stage: a view that shows one avatar and keeps it alive.
//!
//! Each time it is painted the stage asks its `Driver` what the avatar is doing (the
//! conversation's state and the audio that plays now) and its `Stepper` what to do about it: step
//! the runtime, draw one picture that stays, wait, or nothing. The picture is drawn **on the
//! background executor**; the finished picture is assigned, and painted, on the main thread. When
//! a face moves and how often is the rule of `soyeht_avatar_raster::Tempo`; the size is `Pacer`'s,
//! narrower for a while after a frame that cost too much of the drawing thread's processor time. A
//! picture is drawn only for a step that changes something a person can see (`Redraw`). The stage
//! draws only while it is painted: a window that is hidden or minimised stops asking for frames,
//! and the timer that wakes the stage ends with it. A stage that rests has no timer: a change of
//! the conversation or of the window's activation repaints the window, which paints the stage.

use crate::{
    motion::ReducedMotion,
    picture::{drop_picture_on_release, paint_picture, painted, swap_picture},
    theme::{Palette, radius},
};
use gpui::{
    Bounds, Context, Corners, IntoElement, ParentElement, Pixels, Render, RenderImage, Styled,
    Task, Window, div, point, px, rgb, size,
};
use soyeht_avatar::{Audio, Frame, Runtime, State, Tune};
use soyeht_avatar_raster::{
    Avatar, Moment, Pace, Pacer, Rasteriser, Redraw, Stepper, Tempo, Turn, current_frame,
    still_frame,
};
use soyeht_platform::cpu::thread_time;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// What the avatar is doing now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drive {
    /// The state the conversation is in.
    pub state: State,
    /// The audio that plays, with its place in the clip and its level; `None` when it is silent.
    pub audio: Option<Audio>,
}

/// What animates the avatar: asked at each paint with 0 to see what it does now, and at each
/// step with the seconds since the step before.
pub trait Driver: 'static {
    fn drive(&mut self, step: f64) -> Drive;
}

/// An avatar that does nothing but live: idle, with no audio.
pub struct Resting;

impl Driver for Resting {
    fn drive(&mut self, _step: f64) -> Drive {
        Drive {
            state: State::Idle,
            audio: None,
        }
    }
}

/// A picture the drawing thread has finished: BGRA bytes and what it cost.
struct Finished {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    pace: Pace,
    /// The steps of the runtime this picture stands for: its own and the ones before it that were
    /// not drawn.
    steps: u32,
    /// The processor time of the drawing thread, or the time on the clock where the system does
    /// not give it.
    cost: Duration,
}

pub struct AvatarStage {
    palette: &'static Palette,
    avatar: Arc<Avatar>,
    /// The rasteriser, which the drawing thread has while a picture is being made.
    raster: Option<Rasteriser>,
    runtime: Runtime,
    driver: Box<dyn Driver>,
    pacer: Pacer,
    /// Which of the stepped frames are drawn: a step that changes nothing a person can see is not.
    redraw: Redraw,
    /// The steps since the last picture was started that were not drawn.
    skipped: u32,
    stepper: Stepper,
    /// The frame the runtime stepped last.
    last: Option<Frame>,
    /// A picture drawn and not yet on screen.
    finished: Option<Finished>,
    /// The picture on screen.
    picture: Option<Arc<RenderImage>>,
    /// The drawing in progress, and the timer to the next one.
    _drawing: Option<Task<()>>,
    _wake: Option<Task<()>>,
}

impl AvatarStage {
    /// A stage for `avatar`, animated by `driver`. The same `seed` gives the same blinks and
    /// glances.
    pub fn new(
        avatar: Arc<Avatar>,
        driver: impl Driver,
        seed: u64,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Self {
        drop_picture_on_release(cx, |stage: &mut Self| stage.picture.take(), |image| image);
        Self {
            palette,
            runtime: Runtime::new(avatar.package(), Tune::default(), seed),
            raster: Some(Rasteriser::new(Arc::clone(&avatar))),
            avatar,
            driver: Box::new(driver),
            pacer: Pacer::default(),
            redraw: Redraw::default(),
            skipped: 0,
            stepper: Stepper::default(),
            last: None,
            finished: None,
            picture: None,
            _drawing: None,
            _wake: None,
        }
    }

    /// Does what the stage's turn asks: steps, draws, waits or rests.
    fn keep_going(
        &mut self,
        shown: Bounds<Pixels>,
        scale: f32,
        app_active: bool,
        cx: &mut Context<Self>,
    ) {
        if self.raster.is_none() {
            // A picture is being drawn: its end wakes the stage.
            return;
        }
        let Drive { state, audio } = self.driver.drive(0.0);
        // Audio that plays is speech, whatever the conversation says.
        let seen = if audio.is_some() {
            State::Speaking
        } else {
            state
        };
        let across = (f32::from(shown.size.width) * scale).ceil() as u32;
        let turn = self.stepper.turn(Moment {
            now: cx.background_executor().now(),
            state: seen,
            app_active,
            reduced_motion: cx.try_global::<ReducedMotion>().is_some_and(|m| m.0),
            heard: audio.map_or(0.0, |audio| audio.position),
            width: across,
        });
        let (frame, interval) = match turn {
            Turn::Wait(delay) => return self.wake_at(delay, cx),
            Turn::Rests => {
                self._wake = None;
                return;
            }
            Turn::Still { resting } => {
                let from = self.last.filter(|_| resting);
                let frame = still_frame(&mut self.runtime, seen, from);
                (frame, None)
            }
            Turn::CatchUp { interval } => {
                let frame = current_frame(&mut self.runtime, state, audio);
                (frame, Some(interval))
            }
            Turn::Step { step, interval } => {
                let Drive { state, audio } = self.driver.drive(step);
                let frame = self.runtime.step(step, state, audio);
                self.last = Some(frame);
                if !self.redraw.needs_picture(&frame, step) {
                    // Nothing a person can see changed: the runtime was stepped, no picture is
                    // drawn. The stage is still notified when the timer ends, so the window paints
                    // the picture it has again: what a skipped step saves here is the drawing and
                    // the upload of a picture, not the repaint.
                    self.skipped += 1;
                    return self.wake_at(interval, cx);
                }
                self.draw(frame, self.pacer.next(across, interval), cx);
                return;
            }
        };
        self.last = Some(frame);
        // Drawn whatever the rule says; it is told, so that the next step is compared with this.
        self.redraw = Redraw::default();
        self.redraw.needs_picture(&frame, 0.0);
        // A picture that stays has no interval of its own: it is drawn as a face that moves is.
        let interval = interval.or(Tempo::Attentive.interval()).unwrap_or_default();
        self._wake = None;
        self.draw(frame, self.pacer.next(across, interval), cx);
    }

    /// Has `frame` drawn on the background executor; the picture wakes the stage when it lands.
    fn draw(&mut self, frame: Frame, pace: Pace, cx: &mut Context<Self>) {
        let steps = self.skipped + 1;
        self.skipped = 0;
        let Some(mut raster) = self.raster.take() else {
            return;
        };
        let drawing = cx.background_executor().spawn(async move {
            let (cpu, clock) = (thread_time(), Instant::now());
            let picture = raster.render(&frame, pace.width);
            let (width, height, bgra) = (picture.width, picture.height, picture.bgra.to_vec());
            let cost = match (cpu, thread_time()) {
                (Some(before), Some(after)) => after.saturating_sub(before),
                _ => clock.elapsed(),
            };
            let finished = Finished {
                width,
                height,
                bgra,
                pace,
                steps,
                cost,
            };
            (raster, finished)
        });
        self._drawing = Some(cx.spawn(async move |this, cx| {
            let (raster, finished) = drawing.await;
            let landed = this.update(cx, |stage, cx| {
                stage.raster = Some(raster);
                stage
                    .pacer
                    .record(finished.pace, finished.cost, finished.steps);
                stage.finished = Some(finished);
                cx.notify();
            });
            if landed.is_err() {
                // The stage went away while the picture was being drawn.
            }
        }));
    }

    /// Wakes the stage in `delay`, unless it has stopped being painted by then.
    fn wake_at(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self._wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let woken = this.update(cx, |stage, cx| {
                if stage.stepper.painted_lately(cx.background_executor().now()) {
                    cx.notify();
                }
            });
            if woken.is_err() {
                // The stage went away.
            }
        }));
    }

    /// The finished picture as the window's form of an image: the bytes are moved, not copied.
    fn take_finished(&mut self) -> Option<Arc<RenderImage>> {
        let done = self.finished.take()?;
        let image = image::RgbaImage::from_raw(done.width, done.height, done.bgra)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
    }
}

/// The largest place of the canvas's proportions inside `bounds`, centred.
fn contained(bounds: Bounds<Pixels>, canvas: soyeht_avatar::Size) -> Bounds<Pixels> {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let fit = (w / canvas.width as f32).min(h / canvas.height as f32);
    let (shown_w, shown_h) = (canvas.width as f32 * fit, canvas.height as f32 * fit);
    Bounds::new(
        bounds.origin + point(px((w - shown_w) / 2.0), px((h - shown_h) / 2.0)),
        size(px(shown_w), px(shown_h)),
    )
}

impl Render for AvatarStage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .rounded(px(radius::CARD))
            .bg(rgb(self.palette.face))
            .child(painted(cx.entity(), Self::paint).size_full())
    }
}

impl AvatarStage {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let shown = contained(bounds, self.avatar.package().canvas);
        if let Some(image) = self.take_finished() {
            swap_picture(window, &mut self.picture, image, |image| image);
        }
        if let Some(image) = &self.picture {
            paint_picture(window, shown, Corners::all(px(radius::CARD)), image);
        }
        self.keep_going(shown, window.scale_factor(), window.is_window_active(), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    const SQUARE: soyeht_avatar::Size = soyeht_avatar::Size {
        width: 100,
        height: 100,
    };

    #[test]
    fn the_picture_is_centred_in_the_longer_side() {
        let shown = contained(bounds(10.0, 20.0, 400.0, 200.0), SQUARE);
        assert_eq!(shown, bounds(110.0, 20.0, 200.0, 200.0));
        let shown = contained(bounds(0.0, 0.0, 100.0, 300.0), SQUARE);
        assert_eq!(shown, bounds(0.0, 100.0, 100.0, 100.0));
    }

    #[test]
    fn a_resting_avatar_is_idle_and_silent() {
        let drive = Resting.drive(1.0 / 60.0);
        assert_eq!((drive.state, drive.audio), (State::Idle, None));
    }
}
