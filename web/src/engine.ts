import { resourceAddress, type KitModuleManifest } from '@kition/sdk/editor'
import lock from '../../resources.lock.json'

/** The commands that write only comment threads (kit.json `collaboration.comments.commands`): a person who may only comment runs them. */
export const COMMENT_COMMANDS = ['comment.add', 'comment.reply', 'comment.edit', 'comment.resolve', 'comment.move', 'comment.delete'] as const

/**
 * The engine, from this package's own folder. Of the faces text objects are set in it carries Inter;
 * the others (Droid Sans Fallback for Chinese and Japanese, Nanum Gothic for Korean) are files the kit
 * brings (`resources.lock.json`), and are read once a scene's text needs them.
 */
export function engineManifest(): KitModuleManifest {
  return {
    kitId: 'kit.scene',
    base: new URL('./engine/', document.baseURI).href,
    module: 'kition_scene_kit',
    documentClass: 'SceneDocument',
    locked: true,
    commentCommands: COMMENT_COMMANDS,
    // The comment commands are kition-sdk's shared ones (kit.json `collaboration.comments.shared`):
    // the editor names a comment by its own `comment:…` id.
    sharedComments: true,
  }
}

/** The address of each font the kit brings, by its path: for an engine that runs outside the editor's own (a trace worker), which only this page can tell where the host keeps them. */
export async function fontAddresses(): Promise<Record<string, string>> {
  const fonts = lock.files.filter((file) => file.license)
  return Object.fromEntries(await Promise.all(fonts.map(async ({ path }) => [path, await resourceAddress(engineManifest(), path)] as const)))
}
