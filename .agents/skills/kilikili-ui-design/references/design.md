# Design workflow

- Follow the approved Apple-inspired minimal transparent-glass direction in `design/ui/DESIGN.md`; do not reopen style selection unless the owner asks.
- Produce actual raster concepts for key mobile and desktop screens. Do not use code-drawn mockups as a substitute for requested AI-generated previews.
- Cover home, player, dynamic, favorites, profile, search, popular, settings, login, dialogs, sheets, menus, loading, skeleton, empty, error, offline, guest and authenticated states.
- Preserve existing features and controls. Do not invent product behavior.
- Use consistent fixture data and licensed icon resources. Record asset provenance and licenses.
- Design light/dark themes and skin overrides. Avoid hard-coded page colors.
- Logical viewport references: 360x800, 393x852, 430x932, 834x1194, 1280x800 and 1920x1080, adapted to existing platform constraints.
- Glass is a visual language, not a mandate for costly real-time blur. Use a measured translucent fallback.
