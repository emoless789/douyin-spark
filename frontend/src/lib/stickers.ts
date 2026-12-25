import { api } from './api'
import type { DouyinEmoji, DouyinSticker } from './api'

export interface StickerLibrary {
  stickers: DouyinSticker[]
  emojis: DouyinEmoji[]
  /** Set when the sticker panel failed but small emojis still loaded. */
  stickersError?: string
}

let cached: Promise<StickerLibrary> | null = null

/** Loads the Douyin sticker panel and small emoji list once per page session. */
export function loadStickerLibrary(force = false): Promise<StickerLibrary> {
  if (!cached || force) {
    const request = api
      .douyinStickers()
      .then((response) => ({
        stickers: response.stickers ?? [],
        emojis: response.emojis ?? [],
        ...(response.stickersError ? { stickersError: response.stickersError } : {}),
      }))
      .catch((error) => {
        if (cached === request) cached = null
        throw error
      })
    cached = request
  }
  return cached
}

export function clearStickerCache() {
  cached = null
}
