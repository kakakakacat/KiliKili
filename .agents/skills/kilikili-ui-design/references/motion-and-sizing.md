# Motion and sizing

Owner requirements (2026-12-10, #769). They apply to every page, dialog and
overlay, in both the design mockup and the Slint implementation.

## Motion: smooth, appropriate, follows the finger

Every popup, overlay and page change animates, both in and out. No instant
show/hide unless reduced motion is on.

Specify each animation in the page spec with: trigger, from/to state,
duration, easing, what interrupts it, the gesture that drives it (if any),
reduced-motion behavior and fallback.

Direct manipulation ("跟手"):

- While a finger or pointer is dragging, the surface moves 1:1 with it, with
  no animation and no lag. Animate only after release.
- On release, decide from both position and velocity: project the release
  velocity over a short window, then complete or snap back. A fast flick
  completes even if the distance is short.
- The settle animation starts from where the finger left off, and its
  duration scales with the remaining distance. Never restart from the
  beginning.
- Past a limit (sheet above max height, edge of a pager), apply rubber-band
  resistance instead of a hard stop.
- A new gesture or a navigation during an animation takes over from the
  current position. It does not wait for the animation to finish or jump
  back first.
- Vertical scroll and horizontal swipe arbitrate by the dominant axis.
  Nested horizontal strips claim horizontal drags inside them (see
  `SwipeZones` in `tab_swipe.slint`).

Pattern defaults (adjust per page, and record any change):

| Surface | In | Out | Gesture |
|---|---|---|---|
| Secondary page push / pop | slide from trailing edge, previous page shifts about 25% and dims; desktop: short fade + small translate | reverse, faster | touch: edge swipe back follows the finger (except where the OS owns the edge gesture, e.g. Android gesture navigation: animate the system back instead) |
| Cover zoom into detail | cover flies from the card to the player; page fades in | cover shrinks back to the card | back swipe drives the same progress |
| Bottom sheet | translate up from below, scrim opacity tied to progress | translate down | drag follows the finger, list scroll hands off to the sheet at top, velocity projection picks the stop |
| Popover / menu | scale about 0.92→1 + fade, from its anchor | fade, shorter | tap outside to dismiss; dragging inside never dismisses |
| Center dialog | scrim fade + card scale about 0.96→1 + fade | faster fade | none |
| Side panel (desktop) | slide in a short distance + fade | reverse | none |
| Player control layer | fade + small translate of top and bottom bars | same | tap / pointer idle timer |
| Pager tabs | follows the finger; the indicator tracks continuous position | settle | horizontal drag |
| Like / toggle feedback | brief scale + color | none | never loop |

Timing: enter about 220–300 ms with an emphasized decelerate curve (e.g.
`cubic-bezier(0.2, 0, 0, 1)`); exit about 150–200 ms (exits are faster than
entries); press feedback about 100–120 ms. Put durations and curves in
shared motion tokens, not literals scattered across files. Every duration
reads `Design.reduce-motion` and becomes 0 ms (or a plain fade) when it is
on.

Performance: animate transform/position/opacity, never layout-driving sizes
of large content. Do not blur during a transition. Keep the previous page
alive only for the length of the transition.

## Sizing: never hard-code dimensions

Mockup pixels are illustrations at one viewport. The spec and the code
derive sizes from:

- the parent or window size (fractions, `min`/`max`/`clamp`, aspect
  ratios: player 16:9, covers keep the repository's existing ratio);
- semantic tokens in `design.slint` / `theme.slint` (spacing, radii, type
  scale, control heights, touch target minimum);
- content preferred sizes (text, icons) with `elide` or `wrap` instead of
  fixed widths;
- breakpoints already defined in the repository (`Design.compact(...)`,
  the wide layout threshold), not new ad-hoc ones.

Examples: a horizontal strip card width is `clamp(min, available / visible
count, max)`, with height from the cover ratio. A sheet's height is a
fraction of the space below the player, capped by its content. A control
capsule drops items into an overflow menu by measured available width, not
by device class.

A literal pixel value in a spec or in Slint needs a reason in a comment
(e.g. a platform minimum touch target). A spec value is labelled
`derived` with its formula, or `token` with the token name.

Verify at least the smallest and largest logical viewports in
`design.md`, plus one in between, and check that nothing overflows,
overlaps or truncates meaning.
