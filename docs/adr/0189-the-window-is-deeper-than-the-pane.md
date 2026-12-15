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
  the harness circles) was raised by default: `neoRaised` on the Mac and `neo::raised` on the
  desktop started from a pill or card elevation.

## Decision

**A palette role, `window`.** It is the colour of the window and its chrome. Panes keep `face`
and a flat well inside a pane keeps `canvas`. The role is in every palette of
`contracts/design-tokens.json`, so every client generates it (Swift `SoyehtThemePalette.window`,
Rust `Palette.window`, Kotlin `Palette.window`) and no client derives it.

On the nine themes it is the palette's own `well` value: `well` is darker than `face` on every
one of them, the dark ones included (`face` over `window` is 1.15 to 1.41:1; Sunrise Gold,
1.23:1, against 1.09:1 before), so no palette needs a mapping of its own and no colour is new.
It is a separate role, not an alias in code, so that a palette can later give the window a
value that is not its well without touching a view. The e-ink palette has no shadows and few
grey levels: its `window` is its `canvas`, which is what its window already drew.
`contracts/test_design_tokens.py` holds the rule (the window is at least 1.12:1 deeper than the
pane on every theme, and is never the flat-well colour).

On the dark themes `shadowDark` is about the same as `well` (1.01 to 1.03:1), so on the window
the pane's dark shadow no longer shows: the pane stands out by the tonal step and its light
shadow. That is the nature of a neumorphic dark theme, and the step is larger than before.

**Two raised surfaces by default.** The pane shell (`paneShell`, 5 and 10) and the active item
of the rail (`elevation.rail`, 3 and 5) are the raised surfaces of the window. A new
elevation, `flat` (offset 0, blur 0), is what the helpers start from: `neoRaised` and
`NeoPillButtonStyle` on the Mac and `neo::raised` on the desktop draw the face alone for it. A
view that wants a shadow names an elevation; the sheet panel, the task card and the usage
balloon keep theirs because they float over the window.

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
  the ground behind it.
- Neither the contract nor the engine changes. The Mac, desktop and Android outputs of
  `contracts/generate.py` gain the `window` role and the `rail` and `flat` elevations.
