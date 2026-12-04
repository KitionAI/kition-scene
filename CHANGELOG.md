# Changelog

Changes to Kition Scene, newest first. A version is the `version` in `kit.json`.

## Unreleased

- Leases cover every write: the engine plans a command's scopes from a trial run on a fork as well
  as from its table, and refuses (with a notice) a change it cannot coordinate; a grant held since a
  press, a mode, a transform or a field is confirmed again before the edit writes, and a lost one
  cancels the edit; "cannot be reached" refusals say so and are not reported twice.
- The editor's frame follows the redesign: the top bar holds the save state, Ask Agent and More
  (Render Image is in the Render menu, F12); every row of the frame's menus has an icon and the
  rows of a menu differ (object, edit, curve, armature, pose, weight paint and sculpt modes); the
  Chinese menus name X-Ray, Overlays and the edge-loop selections in Chinese; an edit saves itself
  (not in a read-only scene). `tests/frame-ui.mjs` checks it.

## 0.1.0

- The first public version of Kition Scene.
