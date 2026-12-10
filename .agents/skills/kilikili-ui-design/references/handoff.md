# Design handoff

For every page/state/viewport provide:
- approved concept reference and provenance;
- deterministic reference screenshot where feasible;
- machine-readable page spec;
- exact asset paths and license/source;
- measured/approved/inferred/inherited parameter labels.

Specify logical dimensions, scale, safe areas, breakpoints, columns, constraints, anchors, spacing, font family/weight/size/line-height, RGBA colors, opacity, borders, radii, shadows, icon dimensions, crop, z-order, animation trigger/from-to/duration/easing/interruption/driving gesture/reduced-motion, interaction states, accessibility and keyboard behavior.

Do not claim exact dimensions by eyeballing a concept image. Do not embed whole-screen screenshots as functional UI. Keep concept images separate from golden screenshots and implementation screenshots.

Sizes in a spec are relationships, not screenshots: label each value `derived` (with its formula, e.g. `clamp(120, available / 2.6, 176)`) or `token` (with the token name). Plain pixel values are only for illustrated mockups. See `motion-and-sizing.md`.
