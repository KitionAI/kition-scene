# Changelog

Changes to Kition Scene, newest first. A version is the `version` in `kit.json`.

## Unreleased

- The `.kscene` file is kition-sdk's Kition document file (`kition-container`, `KitModel` M25 to
  M27): `meta.json` is written in the shared order, a file is refused as `not-a-scene`, `damaged`
  or `too-new`, and it holds no asset bytes (no `blobs/` entries; a file with one is damaged).
  A package (`save_package`) carries the assets its content names under `assets/<sha256>`; the
  conformance fixtures, the case inputs and the editor's sample are packages, made by the kit's
  own examples. Files of earlier releases are not read, and the repository keeps none.
- A mesh or groomed hair of several parts is named by its parts list, an asset whose bytes list
  the parts' references, so every reference names bytes the host keeps; a session asks for the
  list, then for its parts.
- An image's id is its asset reference (`kition-asset:<sha256>`) wherever an agent or the editor
  sees it: `details.images` lists `{asset, mime, name, size, format, materials}`, texture slots,
  the world, a Displace modifier and an Image node show the id, and `compositor.setImage`, a
  Displace modifier's `image` and `node.setValue` on an Image node take it.
- One form names bytes everywhere (`KitModel` M30): an `Image` record holds its asset reference's
  members (`asset`, `mime`, `name`, `size`) and its `format`, without a separate `hash`, and its
  tool id is its `asset`; the `mesh` and `hair` registers hold the whole buffer's asset reference
  with `chunks` beside it, `{asset, mime, size, chunks?}`; the engine's `assets` lists asset
  references (`{asset, mime, name, size?}`). Files holding the earlier forms are not read.
- Meshes and groomed hair are attachments too: their bytes are cut into parts where the content
  says (16 to 256 KiB), each a `kition-asset:<sha256>` the host's asset store keeps, and the `mesh`
  and `hair` registers hold the parts' manifest. A change carries references only (`blobs` and
  `blobsSince` answer no bytes); an edit makes new only the parts it touched (one sculpt stroke on a
  203,401-vertex grid: 2 new parts, 294 KB to put, a 25.5 KB change, where it sent the whole 13 MB
  mesh before). The editor puts new parts in the store 8 at a time and hands the engine those it
  lacks in batches (`addAssets`). The `.kscene` file still holds the parts' bytes.
- The person's view is written to the host a second after it stops changing, when the document or
  the page goes away, and after each save (it was written after saves only).
- Comments: threads on objects or on the whole scene (`comment.list`, `comment.add`, `comment.reply`,
  `comment.edit`, `comment.resolve`, `comment.move`, `comment.delete`), the shared `CommentThread`
  and `Comment` types beside the content, one undo step each, saved with the scene; the frame's
  comments button and panel, pins over the viewport, and a thread leased by its own id.
- A `.kscene` entry the kit does not know is kept byte for byte and written back by every save (and
  a fork); an entry whose name is not safe makes the file damaged.
- Images are attachments: an `Image` record names `kition-asset:<sha256>` and its MIME type, and no
  change or blob bundle carries image bytes. The editor keeps every image in the host's asset store
  and hands the engine those it lacks (`assets`, `assetBytes`, `wantedAssets`, `addAsset`); a panel
  refuses an image where the host keeps no assets. The `.kscene` file still holds the images' bytes,
  so a headless session that opens it alone renders and exports them.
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
