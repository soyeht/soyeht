# ADR 0186: The safe defaults are shown where the person looks

- Status: accepted
- Date: 2026-12-14
- Builds on contract 18 and ADR 0150 (project trust), contract 16 and ADR 0127 (crash reports), contract 15
  and ADR 0122 (update notices), ADR 0078 (tailnet listeners) and `PRIVACY.md`.

## Context

Other agent tools are criticised for unsafe defaults: a full-access flag on, no sandbox, telemetry, a relay
that reads the person's data. Soyeht's defaults are the opposite, but nothing on screen said so. The mode of
an agent was in the composer, the trust of a folder appeared as one sheet the first time, and the privacy
policy was a file in the repository.

## Decision

1. The header of an agent pane shows its permission mode, with a full-access mode in the warning role. The
   harness's own mode names are kept (the rule of `AgentPermissionModes`); the chip opens the composer's menu.
2. The top bar shows the trust of the folder of the workspace on screen, and a click reopens the question.
3. Preferences has a "Privacy" page of plain sentences. Every sentence is a text of `x-clientPolicy.texts`,
   and each was checked against the code (contract 25, section 3). A change that adds anything that leaves
   the computer changes the page and `PRIVACY.md` in the same pull request.
4. The rules of the two chips are `contracts/vectors/safe-defaults.json`, passed by the Mac and the Windows
   and Linux app.

## Consequences

- The header reserves room for the chip (`paneLayout.headerModeChipWidth`), a token both clients use.
- A claim that stops being true is a visible lie, so the evidence table lives next to the texts.
