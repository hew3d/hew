/**
 * The desktop shell's init script for every frame (preview builds; built into
 * `shells/tauri/src-tauri/src/preview_only/frame_guard.js`). The webview runs
 * it after the shell's own scripts and before any script of the document, in
 * the top document and in every frame, so it is the one thing that runs
 * first in a frame a plugin makes itself. It leaves Hew's top-level documents
 * alone: the only frames in the app are plugin frames.
 */

import { lockFrame } from './frameLock'

if (window !== window.top) lockFrame(window)
