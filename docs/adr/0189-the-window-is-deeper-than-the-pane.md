# ADR 0189: The window is deeper than the pane, and only two surfaces are raised

- Status: accepted
- Date: 2026-12-15

## Context

The owner approved redesign B of the Sunrise Gold frame. Two of its decisions belong to the
shared tokens, not to a view:

- The window and its chrome drew on `canvas`, and so did the flat wells inside a pane. A pane
  (`face`) against that ground was 1.09:1 on every palette, so the shell stood out by its
  shadow alone, and the two clients drew the shadow differently.
- Every control of the chrome (the grid button, the tabs, the window controls, the rail items,
  the harness circles) was raised, each with an elevation of its own.

## Decision

**Two palette roles, `window` and `track`.** `window` is the colour of the window and its
chrome. Panes keep `face` and a flat well inside a pane keeps `canvas`. Both roles are derived
by the generator (`DERIVED_ROLES` in `contracts/design_tokens.py`), never typed per palette:
`window` takes the palette's `well`, `track` its `shadowLight`; a palette may still spell its
own (the e-ink one does: its `window` is its `canvas`, which its window already drew, and its
`track` is its `well`). Every client generates them (Swift `SoyehtThemePalette.window` and
`.track`, Rust `Palette`, Kotlin `Palette`).

`well` is darker than `face` on every theme, the dark ones included (`face` over `window` is
1.15 to 1.41:1; Sunrise Gold, 1.23:1, against 1.09:1 before), so no palette needs a mapping of
its own and no colour is new.

Because `window` equals `well`, **a `well` fill drawn on the window disappears**: the selected
rail item, the groove of a usage ring, the selected workspace tab, the track of a segmented
switch. `track` is the groove for those (1.35 to 1.8:1 against the window on every theme, and
against the arc drawn over it); the selected tab takes the pane's `face`; the selected rail
item is raised. `well` stays the colour of a well inside a pane.
`contracts/test_design_roles.py` holds the rules: the roles are derived and not typed, the
window is at least 1.12:1 deeper than the pane, and a track stands off the window.

On the dark themes `shadowDark` is about the same as `well` (1.01 to 1.03:1), so on the window
the pane's dark shadow no longer shows: the pane stands out by the tonal step and its light
shadow. That is the nature of a neumorphic dark theme, and the step is larger than before.

**Two raised surfaces.** The pane shell (`paneShell`, 5 and 10) and the active item of the
rail (`elevation.rail`, 3 and 5) are the raised surfaces of the window. A new elevation,
`flat` (offset 0, blur 0), is for the rest of the chrome: `neoRaised` and `NeoPillButtonStyle`
on the Mac and `neo::raised` on the desktop draw the face alone for it. The helpers keep
their defaults on the Mac, so a view names `.flat` where the design is flat (the grid button,
the tabs, the window controls, the rail items); the desktop has no default, every call names
an elevation. The sheet panel, the task card and the usage balloon keep theirs because they
float over the window.

**The pane shell is the token.** The desktop drew the shell with the three-shadow stand-in of
`neo::raised` (a dark halo over the light shadow, fitted to the Mac's chained SwiftUI shadows),
which is darker and wider than the approved 5 and 10 along a straight edge. The shell now casts
the two shadows of the token and nothing else, at full strength, blurred by half the token's
blur (GPUI's blur radius is the Gaussian's deviation). The Mac already draws the token.

**Readable text uses `secondary`.** `muted` (2.4 to 2.5:1 on the light themes) is for glyphs,
dividers and disabled things; text that is meant to be read uses `secondary` (3.65 to 3.83:1).
The shared Swift views read `style.secondary` for captions, hints and disclosures.

## Consequences

- A view of the chrome draws on `window`, not `canvas`; a fade at the edge of a scroller uses
  the ground behind it (`Ground` on the desktop).
- Neither the contract nor the engine changes. The Mac, desktop and Android outputs of
  `contracts/generate.py` gain the `window` and `track` roles and the `rail` and `flat` elevations.
