# Skin: 2700 classic Onyx Black (Nokia 2700 classic, RM-561)

`rm561.svg` is the front of the phone and the only source of the skin's
geometry and artwork. This file says how to read it.

```sh
rsvg-convert -z 2 rm561.svg -o idle.png                               # idle sheet
sed 's/ opacity="0"//g' rm561.svg | rsvg-convert -z 2 -o pressed.png  # pressed sheet
resvg --query-all rm561.svg                                           # id,x,y,w,h of every id below
```

## Skin package

A skin is a zip with a manifest, `skin.json`, and its pictures, all at the top
level. `app/shared/render-skin.sh` makes the built-in one from this SVG while the
app is built. The user adds others in the app, under Skins; they are unpacked in
Nemu's data folder. `Skin.kt` reads and checks both.

| field | content |
|---|---|
| `format` | Version of this format: 1, or 2 for a [slide phone](#slide-phones). nemu refuses a higher one and ignores fields that it does not know. |
| `id` | `a-z 0-9 . _ -`, a letter first. The same id again replaces an added skin; the id of a built-in one is refused. |
| `version`, `author` | Shown as written. |
| `name` | Shown as written, and the same everywhere. Begin with the phone, without "Nokia", then what is special about the skin: `2700 classic Onyx Black`. Skins of several phones can stand in one list. For a skin that fits several models, name the series. Up to about 25 characters stay on one line. |
| `license` | SPDX identifier, for example `CC-BY-SA-4.0`. |
| `models` | The phones that the skin fits, for example `["RM-561"]`. |
| `size` | Width and height of the front, in skin units. |
| `screen` | The area of the LCD. All areas are `[x, y, width, height]` in skin units, inside the front. |
| `layers` | `idle`; `overlay`, drawn over the LCD; `pressed`, drawn over everything, clipped to a held key; for the side of a closed [slide phone](#slide-phones) three more. Each has a `file` and may have an `area`; without one it fills the front. Only `idle` is needed. |
| `keys` | The touch area of each key by its name: `soft_left`, `soft_right`, `call`, `end`, `up`, `down`, `left`, `right`, `centre`, `0` to `9`, `star`, `hash`. Keys at the edges, such as `power`, `volume_up` and `camera`, can be missing. |
| `optional` | Keys that the skin leaves out on purpose. For the RM-561 only `end` can be one. |

Pictures may have any resolution up to 4096 pixels a side. Here they have 2
pixels per unit: `idle.png` is the whole front, `pressed.png` the same with every
key lit, `glare.png` only `screen_glare`, cropped to its area.

### Slide phones

Format 2 is for a phone that is slid open and closed. It has both states, each complete. `size`, `screen`, `layers` and `keys`
do not stand at the top level, but in `states.open` and in `states.closed`, with their own pictures:

```json
{"format": 2, "id": "…", "name": "…", "models": ["RM-146"],
 "states": {"open":   {"size": [482, 1314], "screen": […], "layers": {"idle": {"file": "open-idle.png"}}, "keys": {…}},
            "closed": {"size": [482, 924],  "screen": […], "layers": {"idle": {"file": "closed-idle.png"}}, "keys": {…}}}}
```

- The keys that the slider covers are left out of `closed`. The open phone has all keys.
- The app makes the open phone as large as it fits. The closed one keeps that scale and is in the middle too. So the upper
  part goes down by half the way while the phone closes, and the lower part comes up behind it. For that,
  `closed` has the same `screen` and the same width as `open`, and it is not higher. The app refuses other skins.
- Both pictures have the upper part at the top, and it has the size of the closed phone. Where it has no key and no display,
  a finger can move it up and down. It stays where the finger holds it. Released, it goes on to the nearer end, or the
  way a fast finger went.
- While the phone slides, the lower half of the open picture goes up behind the closed one. So `closed` is transparent
  outside the phone.
- Some keys of the lower part can stand out beside the upper one, such as volume and camera. For those, `closed` can have
  three more layers, all of them or none: `side`, only these keys; `side_pressed`, the same while they are held, both
  transparent around the keys; and `behind_side`, what `idle` shows in this area without them. They are used while the
  phone slides: the keys go with the lower part, over the edge of the upper one. Everywhere else the keys are drawn as
  usual, in `idle` and `pressed` of both states. Without these layers they fade from one place to the other.
- A skin of format 1 also works for such a phone, but always looks the same.

A second face, large keys, is a layout in the app and not a package. It
fits every display, and it is what the app shows when a skin cannot be loaded.

`render-skin.sh` takes the areas from `resvg --query-all`: `body` is the size (it must
fill the viewBox from 0,0), `screen`, `screen_glare`, and every `key_*` without
its prefix, except `key_dpad`. That is the bounding box of a whole group, so the
artwork of a key must stay inside its touch region. Otherwise the region in the
app grows. For a slide phone it gets the drawing of the closed one too. A group `side` around keys in that one
makes the three layers for the side.

## Geometry

- `viewBox="0 0 460 1092"`, portrait. 10 units are 1 mm on the real phone
  (46 × 109.2 mm). Scale uniformly to fit, centre, pad with black.
- No element with an id has a transform on it or above it, except `nokia`:
  every `x`/`y`/`width`/`height` is already in viewBox units.
- The corners outside `body` are transparent.

## Elements

| id | what it is |
|---|---|
| `body` | Shell: side wall, chrome, glossy face panel, matte keypad panel. Fills the viewBox. |
| `screen` | LCD window, a plain `<rect>`, 324 × 432 (3:4). |
| `earpiece` | Speaker slot with mesh dots. |
| `nokia` | Logotype, a `<text>` stretched 1.38× horizontally. |
| `screen_glare`, `body_shine` | Decorative reflections; safe to drop. |
| `key_soft_left`, `key_soft_right` | Selection keys (white dashes). |
| `key_call` | Send key, green handset. |
| `key_power` | The power key of phones that have one besides the end key. A skin may leave it out. |
| `key_volume_up`, `key_volume_down` | The two halves of a volume key at the side. A skin may leave them out. |
| `key_end` | End key, red handset; also the power key where there is no `key_power`. On the power chip, not in the keypad matrix. Held, it switches the phone off, so the app gives a long press no meaning of its own. |
| `key_dpad` | The scroll key artwork (chrome ring and centre key). Not a touch region itself. |
| `key_up`, `key_down`, `key_left`, `key_right`, `key_centre` | The five touch regions of the scroll key, nested in `key_dpad`. |
| `key_1` … `key_9`, `key_0`, `key_star`, `key_hash` | Numeric block, rows 1 2 3 / 4 5 6 / 7 8 9 / * 0 #. |

## Touch regions

The touch region of a key is **the first child `<rect>` of its group**
(every `key_*` except `key_dpad`). The regions do not overlap. They are
larger than the legends on purpose:

- the 12 numeric keys tile the keypad panel, 3 × 4;
- the outer 36 units at each side and the lowest 24 are free, because the hand
  that holds the phone touches them;
- the direction keys reach past the chrome ring, `key_up` as far as the
  lower edge of the LCD window.

A touch that lands between two regions or outside them belongs to no key:
nothing is better than the wrong key.

## LCD

Draw the emulator's 240 × 320 frame into the `screen` rect. The rect has the
same 3:4 aspect, so the frame is never distorted (1 LCD pixel = 1.35 units).
`screen` is filled with the colour of the unlit panel, shown before the first
frame arrives.

`screen_glare` sits above `screen` in the file, so on the idle sheet the LCD
covers it. To keep the reflection over live content, render it alone
(`resvg -z 2 --export-id screen_glare rm561.svg glare.png`) and draw it into
the `screen_glare` area after the frame.

## Pressed state

The keypad of the 2700 classic is one membrane: keys do not travel visibly,
so nothing is translated. A pressed key lights up instead.

Each touch-region rect is also the pressed look of its key, painted with
`opacity="0"`. Removing that attribute everywhere gives the pressed sheet
(second command above; keep the leading space in the pattern, it protects
`stop-opacity`). While a key is held, draw the pressed sheet clipped to the
key's touch region, over the idle sheet.

The sheet, not the region, decides what lights up: tiles are clipped to their
panel at the rounded corners, and a direction key darkens only its side of
the chrome ring.

| key | pressed look |
|---|---|
| Numeric, selection, send, end, `key_centre` | Backlight tile `#cfe4ff` at 22 %, 12-unit corners. |
| `key_up`, `key_down`, `key_left`, `key_right` | Shadow `#05070a` at 50 % on the ring. |

## Colours and materials

| part | finish | colour |
|---|---|---|
| Side wall | Charcoal plastic | `#17181b` |
| Trim ring, band above the keypad, scroll-key ring | Chrome | gradient `#f8fafb` … `#7b8189` (`#chrome`) |
| Face panel (earpiece, LCD window, navigation keys) | Glossy black | `#0b0c0e` |
| Keypad panel | Matte charcoal | `#1c1e22`, ridges `#08090a` |
| Unlit LCD | | `#0a0e13` |
| Logotype | Silver print | `#c9ced6` |
| Keypad and selection-key legends | Backlit, white-blue | `#dbe6f5` |
| Send legend | Backlit green | `#35d44f` |
| End legend | Backlit red | `#ff3b3b` |
| Pressed backlight | White-blue | `#cfe4ff` |

Gradients are used for the chrome and the screen glare only.

## Fonts

Legends and logotype are live text in Liberation Sans, falling back to Arimo,
Arial and Helvetica. The four share the same metrics, so the layout holds on
any machine that has one of them. Render the sheets at build time; do not
depend on fonts on the device.

## Provenance

Drawn from scratch for nemu from the proportions of the real phone
(GPL-3.0-or-later, like the rest of the repository). It contains no traced
or embedded third-party artwork; the logotype is plain text.
