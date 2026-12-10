//! The approved typefaces: Nunito for the window chrome, Inter for the interface inside panes,
//! JetBrains Mono for terminals and code and Courier Prime for the page of a screenplay (family
//! names come from the design tokens). The font files are the Mac app's own resources, embedded
//! from there so that no second copy exists. The one exception is Inter: GPUI on Linux draws a
//! variable font at its default weight, so every weight (regular, medium, semibold, bold and extra
//! bold) is instanced from the Mac's variable `Inter.ttf` by `scripts/instance_inter_fonts.py` and
//! embedded, and the variable file itself is not: 0.6 MB of the window, and the regular weight of
//! the variable font was the only one drawn from it. The same script cuts the italic and bold
//! italic faces (Inter's own slant), so that `*emphasis*` in a reply is drawn in an italic face
//! instead of the upright one.

use gpui::App;
use std::borrow::Cow;

const FILES: [&[u8]; 16] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../assets/fonts/Inter-ExtraBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../assets/fonts/Inter-BoldItalic.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/JetBrainsMono-Medium.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/JetBrainsMono-SemiBold.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/Nunito-Regular.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/Nunito-SemiBold.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/Nunito-Bold.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/CourierPrime-Regular.ttf"),
    include_bytes!("../../../../mac/Resources/Fonts/CourierPrime-Bold.ttf"),
];

/// Makes the bundled faces available to the text system.
pub fn register(cx: &App) {
    let faces = FILES.iter().map(|bytes| Cow::Borrowed(*bytes)).collect();
    // The text system's error is a message that can name a file: the event says what failed.
    if cx.text_system().add_fonts(faces).is_err() {
        soyeht_platform::log::event("desktop.fonts_failed", &[]);
    }
}
