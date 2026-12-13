import { defineConfig } from 'vite'

// Only private model, receipt and UI snapshot properties in the single application chunk may be renamed.
// Exclude IPC fields, host APIs and all external contracts.
const internal = /^(state|view|fileError|pendingWrap|copyOnly|uncertain|recovering|conflicted|hasCopy|canReceive|checkpoint|retryPending|retryDraft|syncWrap|exiting|mutate|send|reads|before|rejection|offer|exhausted|left|flush|observe)$/

export default defineConfig({
  plugins: [{
    name: 'desk-html-lf',
    transformIndexHtml: {
      order: 'pre',
      handler: html => html.replace(/\r\n?/g, '\n')
    }
  }],
  build: {
    modulePreload: { polyfill: false },
    rolldownOptions: {
      output: { minify: { mangleProps: { include: internal } } }
    }
  }
})
