// The links that add Nemu to Obtainium, an app that installs and updates apps from their releases. The start page and the download
// page take them from here, and a test compares those in README.md. To print them: node src/obtainium.js
import { argv } from 'node:process'
import { pathToFileURL } from 'node:url'

const source = { url: 'https://github.com/depau/nemu', author: 'depau' }
const apps = {
  stable: {
    id: 'eu.depau.nemu', ...source, name: 'Nemu',
    settings: {
      includePrereleases: false,
      fallbackToOlderReleases: true,
      apkFilterRegEx: String.raw`^nemu-[0-9.]+\.apk$`,
      versionDetection: true,
    },
  },
  nightly: {
    id: 'eu.depau.nemu.nightly', ...source, name: 'Nemu Nightly',
    settings: {
      includePrereleases: true,
      fallbackToOlderReleases: true,
      filterReleaseTitlesByRegEx: '^Nemu Nightly$',
      apkFilterRegEx: String.raw`^nemu-nightly\.apk$`,
      // There is one release, whose files are replaced: its tag and its own date stay. Only the date of the APK tells of a new one.
      useLatestAssetDateAsReleaseDate: true,
      releaseDateAsVersion: true,
      versionDetection: false,
    },
  },
}

// GitHub and some browsers do not open obtainium:// themselves, so the links go over Obtainium's own page.
const link = ({ settings, ...app }) =>
  `https://apps.obtainium.imranr.dev/redirect?r=obtainium://app/${encodeURIComponent(JSON.stringify({ ...app, additionalSettings: JSON.stringify(settings) })).replace(/[()]/g, c => `%${c.charCodeAt().toString(16)}`)}`
export const stable = link(apps.stable), nightly = link(apps.nightly)

if (import.meta.url === pathToFileURL(argv[1] ?? '').href) console.log(`${stable}\n\n${nightly}`)
