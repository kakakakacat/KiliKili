# KiliKili UI — Apple-inspired Minimal Glass

**Approved direction:** Apple-inspired minimal transparent glass, selected by the project owner on 2026-12-08. This is an original KiliKili visual language, not an Apple UI clone.

## Visual principles
- Quiet, content-first composition with generous whitespace.
- Translucent floating surfaces, thin bright borders, subtle highlights and restrained shadows.
- Minimal monochrome line icons with consistent stroke and optical alignment.
- Soft neutral backgrounds, near-black primary text and restrained KiliKili pink accent.
- Rounded capsules for navigation and key controls; avoid excessive nested cards.
- Preserve video artwork as the visual focus.

## Navigation and responsive layout
- Mobile: floating Liquid Glass bottom bar; icon above label; safe-area-aware placement.
- Desktop: compact sidebar and adaptive video grid; desktop is art-directed, not a scaled phone layout.
- Keep existing page routes, navigation callbacks and unread indicators.

## Glass material tiers
- High: backdrop blur and subtle highlight only on supported backends and limited surfaces.
- Standard: translucent fill, 1px edge and restrained shadow.
- Lite: static translucent/solid fill and edge; use on weak GPUs and unsupported renderers.
Never continuously blur large scrolling or video surfaces. Preserve a legible opaque fallback.

## Tokens
The initial Slint implementation lives in `app-slint/ui/design.slint`, `theme.slint`, `glass_nav.slint` and shared components. Treat code tokens as the implementation source; this document describes intent, not a duplicate numeric token table. Keep semantic tokens skin-aware and light/dark compatible.

## Animation handoff
Every animation spec must state trigger, from/to state, duration, easing, interruption/cancellation, reduced-motion behavior and fallback. Prefer native Slint transitions:
- navigation selection: short position/color transition with restrained spring-like settling;
- dialog/sheet: opacity + vertical translation, with a non-motion reduced-motion path;
- like/favorite actions: brief scale/opacity feedback, never prolonged looping;
- page transitions: subtle fade/translation; avoid parallax that competes with video.

Durations shown in concept demos are provisional until implemented and reviewed in the actual Slint renderer.

## Scope
Home, player, dynamic, favorites, profile, search, popular, settings, login, all dialogs/sheets/menus, loading/skeleton/empty/error/offline states, guest/authenticated states, mobile/tablet/desktop, light/dark and skins.

## Reference concepts

- [Home and player concept board](references/concepts/home-player.jpg)
- [Dynamic, favorites and profile concept board](references/concepts/dynamic-favorites-profile.jpg)
- 直播 / 直播间 / 分区 / 番剧 / 影视 / 热门（#808）：Claude 画布「KiliKili 直播 / 分区 / 番剧 / 影视 / 热门 · 玻璃化设计稿」，所有者 2026-12-11 批准，直播间改为跟随主题；规格 `specs/tabs-live-808.json`。

These compressed repository previews preserve the selected art direction; consult the original high-resolution conversation attachments when inspecting fine details. Concept images are illustrative, not pixel-perfect golden screenshots. Deterministic reference captures and exact specs must be approved separately before visual-diff acceptance.

## Search module (#831)

The owner selected the light and dark mobile/desktop concept direction on 2026-12-12. Implementation handoff: [search-831.json](specs/search-831.json). Original concept boards are pending binary upload; this handoff is not a golden screenshot. Existing search routes and navigation visibility take precedence over the illustrative navigation in the boards. Actual filter options and immediate-apply semantics take precedence over illustrative reset/confirm actions. No new search API or navigation tab.
