// The route check's background: the routes a plugin's Worker could try, run
// under the same lockdown any plugin background runs under, and the window's
// settings, kept so they survive a window that a route closes.
;(function () {
  'use strict'
  hew.surfaces.handle('save', async (settings) => {
    await hew.storage.set('settings', settings)
  })
  hew.surfaces.handle('load', async () => (await hew.storage.get('settings')) || null)
  hew.surfaces.handle('run', async ({ urls }) => {
    const out = []
    for (const { id, url } of urls) {
      const route = ROUTES.find((r) => r.id === id)
      let said
      try {
        said = JSON.stringify(await HEW_ROUTES[route.file](url))
      } catch (e) {
        said = 'threw ' + e.name + ': ' + e.message
      }
      out.push({ id, url, said })
    }
    return out
  })
})()
