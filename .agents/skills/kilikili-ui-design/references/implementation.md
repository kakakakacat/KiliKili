# Slint implementation

Inspect the installed Slint version, renderer/backend, Cargo features, existing globals, components, Rust callbacks and data models. Do not assume CSS properties or browser APIs exist in Slint.

- Reuse existing components and preserve Rust business logic and player ownership.
- Centralize semantic tokens and honor skin override precedence.
- Preserve navigation, playback, scrolling, keyboard, touch, accessibility and platform safe areas.
- Use Slint layout primitives and constraints; avoid arbitrary absolute positioning.
- Avoid repeated image decoding, expensive full-screen passes, per-frame blur and unnecessary property updates.
- Provide reduced-motion behavior and renderer-compatible fallbacks.
- Follow repository build/test commands; do not invent successful validation.
- Do not add mandatory coverage thresholds or permanent visual CI gates unless requested.
