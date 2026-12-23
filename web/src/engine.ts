import type { KitModuleManifest } from '@kition/sdk/editor'

/** The commands that write only comment threads (kit.json `collaboration.comments.commands`): a person who may only comment runs them. */
export const COMMENT_COMMANDS = ['comment.add', 'comment.reply', 'comment.edit', 'comment.resolve', 'comment.move', 'comment.delete'] as const

/**
 * The faces text objects are set in where Inter, which the engine carries, has no letter: Droid
 * Sans Fallback for Chinese and Japanese, then Nanum Gothic for Korean. The engine gets them once a
 * scene's text wants them (its `wantsFonts`), so other scenes never load them.
 * `scripts/build-engine.sh` copies them from kition-fonts.
 */
export function textFonts(): string[] {
  return ['DroidSansFallbackFull.ttf', 'NanumGothic-Regular.ttf'].map((file) => new URL(`./fonts/${file}`, document.baseURI).href)
}

/** The engine, from this package's own folder. */
export function engineManifest(): KitModuleManifest {
  return {
    kitId: 'kit.scene',
    base: new URL('./engine/', document.baseURI).href,
    module: 'kition_scene_kit',
    documentClass: 'SceneDocument',
    lazyFonts: textFonts(),
    commentCommands: COMMENT_COMMANDS,
    // The comment commands are kition-sdk's shared ones (kit.json `collaboration.comments.shared`):
    // the editor names a comment by its own `comment:…` id.
    sharedComments: true,
  }
}
