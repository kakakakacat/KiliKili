---
name: kilikili-ui-design
description: Redesign, implement and visually verify KiliKili Rust/Slint UI across mobile and desktop. Use for pages, dialogs, navigation, icons, themes, skins, animations, responsive layouts, design tokens and screenshot comparison.
---
# KiliKili UI Design

Read root AGENTS.md first. Preserve its issue, milestone, CI, validation, commit and merge rules.

## Approved visual direction
Use the approved KiliKili Apple-inspired minimal transparent-glass direction documented in `design/ui/DESIGN.md` and its concept references. This is an original KiliKili design, not an Apple UI clone. Use restrained translucent surfaces, thin bright edges, soft shadows, generous whitespace, crisp typography, fine monochrome icons and restrained pink accent. Maintain light and dark themes.

## Workflow
1. Inventory existing Slint routes, components, dialogs, states and Rust callbacks before editing. Run `python3 .agents/skills/kilikili-ui-design/scripts/inventory.py .` as a discovery aid.
2. Reuse approved concept references. Where no approved reference covers a page or state, build a mockup (phone portrait, landscape where it applies, desktop; light and dark) and get the owner's approval before writing Slint. Create per-page machine-readable specs and asset lists. Mark measured, approved, inferred, inherited, token and derived values distinctly.
3. Implement shared semantic tokens and reusable Slint components before page-specific styling. Preserve business behavior, navigation, playback, accessibility, skins and platform safe areas.
4. Generate or retrieve actual raster assets only when needed. Use SVG for scalable interface icons from a consistent licensed set; do not use generated bitmaps for functional icons.
5. Design and specify motion for every popup, overlay and page change, both in and out: trigger, start/end state, duration, easing, interruption, driving gesture, reduced-motion behavior and fallback. Gesture-driven surfaces (sheets, back swipe, pagers) must follow the finger 1:1 and settle by position and velocity. Prefer Slint native animations over GIFs in production UI. See `references/motion-and-sizing.md`.
6. Capture real Slint screenshots using the repository's available harness. Compare only deterministic references with identical viewport, renderer, fonts, theme, fixtures and animation state. Use the bundled compare script.
7. Report actual commands/results, screenshots, diffs, unsupported effects, platform gaps and unverified states. Never claim visual fidelity or tests without evidence.

## Approved design constraints
- Mobile: floating Liquid Glass bottom navigation; icon above label; generous touch targets and safe-area clearance.
- Desktop: restrained sidebar/top controls and adaptive content grid; do not merely scale mobile layouts.
- Content: prioritize video artwork and readable metadata; retain the repository's 16:10 cover ratio unless a page-specific approved spec says otherwise.
- Glass: default to translucent fill + fine edge + restrained shadow. Use real backdrop blur only where supported and measured; provide opaque/lightweight fallback. Never continuously blur large scrolling/video surfaces on weak GPUs.
- Tokens: semantic colors, typography, spacing, radius, glass surfaces and motion must be centralized and skin-aware.
- Motion: smooth, appropriate and follows the finger; no instant show/hide of popups, overlays or pages unless reduced motion is on. Motion durations and curves are shared tokens.
- Sizing: never hard-code dimensions. Derive sizes from parent/window size, ratios, `clamp`, semantic tokens and content; mockup pixels are illustrations only. A literal needs a stated reason.
- Accessibility: focus, keyboard, touch, contrast, labels and reduced-motion alternatives remain functional.

## References
- `design/ui/DESIGN.md`: approved style direction and page scope.
- `references/design.md`: visual design workflow.
- `references/handoff.md`: design-to-code specification.
- `references/implementation.md`: Slint implementation rules.
- `references/motion-and-sizing.md`: motion patterns, follow-finger rules and sizing derivation (owner requirements).
- `references/verification.md`: screenshot verification.
- `references/repository-integration.md`: AGENTS integration.
