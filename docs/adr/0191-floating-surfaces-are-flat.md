# ADR 0191: Floating surfaces are flat, and only what rests on the window is raised

- Status: accepted
- Date: 2026-12-15

## Context

Every menu, popover, tooltip, sheet and Preferences page of the clients was built from the raised
(neumorphic) surface at its largest elevation. A pair of light and dark shadows says "pressed out
of the same sheet of material", which is false for a thing that floats above the window, and on a
mid-tone palette such as Sunrise Gold the light halo and the dark shadow at offset 9, blur 18 read as
a brown smear around each one. Inside them, fields were inset wells, buttons were raised or
accent-filled pills, the chosen row had a fill, a bold weight and a check, and section headers were
capitals in `muted` (2.5:1 on gold). The owner called the menus very ugly, and approved proposal C.

## Decision

There are two kinds of surface and they are never mixed.

- **Resting surfaces** sit on the window: the pane shell and the active rail item. They may be raised
  (ADR 0189).
- **Floating surfaces** sit above it: menus, popovers, tooltips, sheets, Preferences. Each is a flat
  `face`, a 1 px hairline of `well` and one ink shadow below (`neo::floating`). Nothing inside is
  raised or inset: a row has the `hover` fill, a field is `canvas` under a hairline, a button is an
  ink fill (one per surface) or a hairline, and the chosen row of a list has a check and no fill.

The values are tokens of `contracts/design-tokens.json`, in shared sections because the Mac draws the
same surfaces: `floating` (the two shadows and the scrim), `menu`, `control`, `sheet` and
`preferences`, and `space.x24`. The hairline is the palette's `well` and the border-colour role is not
a new palette role: an alias would add a name to every client for the same colour.

An ink shadow is dark. On the palettes whose ink is a light text colour the surface casts the
palette's `well`, the dark end of the palette. The generator computes that once as the palette role
`cast` (`cast_role` in `contracts/design_tokens.py`), which every client reads. That colour is close to the face,
so a dark palette takes the `floating.dark*` opacities (stronger shadows and scrim), also tokens.
The popover with a form is `layout.switchPopoverWidth`, 380 for both clients, and a field that has
the keyboard draws a `control.focusWidth` border of `accent`.

`scripts/check_floating_surfaces.py` reads every file of the desktop's `views/` and rejects the raised
and inset helpers in it. Its `ALLOWED` list names the few files of a resting surface (the top bar,
the rail, the theme swatch) with a reason; an entry whose file is flat fails the gate.

## Consequences

The desktop client moves first (menus, sheets, tooltips, fields, selects, switches, Preferences). The
Mac and iPhone follow, reading the same tokens, and their view files join the check. A person-visible
name is "agent", never "harness".

### The Mac

The Mac draws every floating surface through one modifier of `SoyehtClient`, `floatingSurface(_:casts:)`
(`FloatingSurface.swift`), and its controls through `FloatingButtonStyle`, `floatingField` and
`FloatingMenuRow` (`FloatingControls.swift`); no view builds its own variant. The shadow colour is
`SoyehtThemeColors.cast`, the Swift side of the cast-colour rule. Preferences and the editor palette are
in-window overlays that draw their own surface and a `floatingScrim()`. A system sheet or popover is framed
and shadowed by the system, so inside it the surface draws only the `face` (`casts: false`, or
`macSheetSurface`). The composer's model, effort and permission-mode choices are a floating popover of
rows on the Mac (`FloatingMenuPopover`), because the system menu cannot draw a second line, a check and no
fill; the phone keeps its system menus. A menu is as wide as its longest row needs, between
`menu.minWidth` and `menu.maxWidth` (`FloatingMenuWidth`); past that a row's title and description
wrap and the row grows, so nothing a person reads to choose is cut. The files of these surfaces are
in `MAC_FILES` of `check_floating_surfaces.py`.
