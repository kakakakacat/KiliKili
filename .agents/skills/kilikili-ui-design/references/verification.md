# Visual verification

Use identical viewport, device scale, renderer, fonts, theme, fixture data and animation state for reference and actual screenshots. Freeze dynamic data; mask video regions only with documented reasons.

Capture real Slint output with the repository harness. Software rendering may differ from production GPU; verify glass/video overlays on target backends where available. If screenshot capture is unavailable, mark it unverified; never substitute generated pictures.

Run:
`python3 .agents/skills/kilikili-ui-design/scripts/compare.py expected.png actual.png --diff diff.png --report report.json`

SSIM >= 0.97 is a diagnostic target on stable comparable regions, not an automatic pass or merge gate. Inspect diffs manually. Check overflow, overlap, missing controls, keyboard focus, touch targets and functional smoke paths. Report tested and untested platforms separately.
