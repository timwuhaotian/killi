---
name: killi
description: An opinionated AI coding agent for the terminal.
colors:
  midnight: "#060e20"
  ink: "#f2f6ff"
  sky: "#96caff"
  coral: "#ff9386"
  line: "#283751"
  notes: "#b9c8e2"
  failure: "#ff928e"
  success: "#84e6bd"
typography:
  body:
    fontFamily: "system-ui, sans-serif"
    fontSize: 17px
    lineHeight: 1.6
  terminal:
    fontFamily: "Menlo, Consolas, 'Liberation Mono', monospace"
    fontSize: 15px
    lineHeight: 1.55
rounded:
  terminal: 15px
  action: 9px
---

## Overview

Center the pixelated killi wordmark and terminal replay over the midnight landscape. Show the failing test, edit and passing run before the Install action. Below it, switch to left-aligned workflow notes, installation instructions and FAQ.

## Colors

Use ink on midnight for headings and lighter blue-gray notes text for prose. Sky marks links in the notes, code and tool labels. Coral marks the prompt, playback progress and actions. Pair red removals and green additions with explicit − and + signs.

## Typography

Use system type for prose and controls, monospace for the header brand, commands and terminal output. Set section headings at `clamp(30px, 4vw, 44px)` with 1.18 line height and −0.035em tracking.

## Layout

Align the 730px terminal with the content of a 780px notes column with 25px side padding. Give sections 64px vertical padding and a 1px divider. At 900px and below, cap the terminal at 655px. At 670px and below, stack command definitions, remove diff indentation, reduce section padding to 42px and use 12–14px terminal text.

## Elevation & Depth

Give the wordmark a hard 5px blue shadow. Separate the terminal from the landscape with a dark `#080e1c` surface and a 1px `#506789` border. Keep the notes flat.

## Shapes

Keep the pixel artwork crisp. Round the terminal corners by 15px and the Install link and command strip by 9px.

## Components

- **Replay:** Place three colored dots and a centered title above the transcript. Below it, pair Replay, Play or Pause with a 4px timeline and tabular clock.
- **Install:** Use a bold dark label and down arrow on coral with 11px × 24px padding. Lighten the fill to `#ffb1a7` on hover.
- **Command strip:** Pair wrapping 14px code with a coral Copy button. Show Copied or Copy manually for 2.5 seconds.
- **FAQ:** Use native disclosures with coral markers and thin rules between questions.

## Do's and Don'ts

Keep buttons at least 44px tall and keyboard focus visible. Give the timeline a 40px seek target and a sky focus outline. Enable smooth scrolling only when reduced motion is not requested.
