# Skin: 3310 Dark Blue (Nokia 3310, NHM-5)

`nhm5.svg` is the front of the phone and the only source of the skin's geometry
and artwork. It follows the rules of `rm561.svg` (see `README.md`); this file
says where it differs and how to read it.

```sh
rsvg-convert -z 2 nhm5.svg -o idle.png                                        # idle sheet
sed '/id="lit"/!s/ opacity="0"//g' nhm5.svg | rsvg-convert -z 2 -o pressed.png   # every key pressed
sed 's/id="lit" opacity="0"/id="lit"/' nhm5.svg | resvg -z 2 --export-id lit - lit.png   # light of the keys, alone
resvg -z 2 --export-id screen_frame nhm5.svg frame.png                        # edge of the glass, alone
resvg --query-all nhm5.svg                                                    # id,x,y,w,h of every id below
```

`lit.png` and `frame.png` are as large as what is in their group, and belong at the place that
`--query-all` gives for its id. Do not use `--export-area-page` with `--export-id`: `resvg` 0.51
then draws the group at the wrong place on the page. The app does all this in
`app/shared/render-skin.sh`.

`resvg` 0.51 and `rsvg-convert` 2.63 draw the file alike: at 2 pixels per unit
about 150 of 2.2 million pixels differ by more than 6 %, in all three states.

## Geometry

- `viewBox="0 0 480 1144"`, portrait. 10 units are 1 mm on the real phone
  (48 × 113 mm). The shell takes the lower 1130 units. The upper 14 are room
  for the power key, which sits on the top edge of the real phone and would
  not be seen from the front; here it stands out above the shell.
- `body` fills the viewBox from 0,0. Outside the shell it is transparent.
- No element with an id has a transform on it or above it. The tilted ovals
  of the keypad are written out as curves for that reason.

## Elements

| id | what it is |
|---|---|
| `body` | Shell, the light grey band with its bowl, the cover inside the band, and the foot of the power key. Fills the viewBox. |
| `earpiece` | The groove with five holes. |
| `logo`, `nokia` | The plate, 155 × 32, and the logotype, see "Sources". |
| `screen` | The glass of the display, a plain `<rect>`, 336 × 234. |
| `screen_frame` | The edge of the glass. It lies over `screen` and gives it its shape. |
| `navi` | The artwork of the three keys below the display. Not a touch area. |
| `key_menu` | The wide silver key with the blue stroke. |
| `key_clear` | The `C` key at its left. |
| `key_up`, `key_down` | The two halves of the double key at its right. |
| `key_end` | The power key. Held, it switches the phone on and off, so the app gives a long press no meaning of its own. |
| `key_1` … `key_9`, `key_0`, `key_star`, `key_hash` | The twelve ovals, rows 1 2 3 / 4 5 6 / 7 8 9 / * 0 #. |
| `lit` | The light of the keys, hidden. |

`shape_*`, `oval_*`, `leg_*` and the gradients are in `<defs>`: outlines and
legends that are drawn more than once. `resvg --query-all` does not list them.

**The double key: the upper right half is up.** Its mark there points up and to
the right, the one at the lower left points down and to the left. All five
photographs of the front show it so.

## Touch areas

The touch area of a key is **the first child `<rect>` of its group**. It is
never visible, in any state. The areas do not overlap, and `resvg --query-all`
gives exactly these rectangles for the `key_*` groups:

| key | x, y, width, height | key | x, y, width, height |
|---|---|---|---|
| `end` | 132, 0, 216, 44 | `menu` | 158, 588, 174, 60 |
| `clear` | 64, 624, 88, 92 | `up` | 341, 618, 74, 108 |
| `down` | 262, 654, 71, 90 | | |
| `1` | 48, 747, 104, 66 | `2` | 185, 765.5, 110, 63 |
| `3` | 328, 747, 104, 66 | `4` | 53, 826, 104, 66 |
| `5` | 185, 846.5, 110, 63 | `6` | 323, 826, 104, 66 |
| `7` | 58, 906, 104, 66 | `8` | 185, 927.5, 110, 63 |
| `9` | 318, 906, 104, 66 | `star` | 63, 988, 104, 66 |
| `0` | 185, 1007.5, 110, 63 | `hash` | 313, 988, 104, 66 |

The first areas filled the whole lower half of the phone. The user pressed keys
by accident with them (2026-12-28), so now:

- **Each area is its key with a margin** of 6 to 8 units, 0.6 to 0.8 mm on the
  real phone. What lies between belongs to no key: where a finger lands between
  two keys, nothing is better than the wrong one.
- **The outer 48 units at each side are free,** because the hand that holds the
  phone touches them. No area reaches beyond the shell, except that of the power
  key, which stands out above it.
- When the whole front is 876 dp high, one unit is 0.766 dp: the ovals have
  about 80 × 50 dp, the menu key 133 × 46, the power key 165 × 34.
- The three keys below the display are slanted, and the outline of each
  reaches into the rectangle of its neighbour. So their artwork is in `navi`
  and not in the key groups, which hold only the rectangle and the pressed
  look. The tips that lie between two keys belong to none: 12 units at the left
  end of the menu key, 11 at the inner corner of `C`, and 8 units around x = 337
  between the two marks of the double key.

## Display

Nemu draws into `screen`: 84 × 48 dots in the middle, with 4 dots free at the
left and right and 2 above and below. That makes 92 × 52 cells of
3.652 × 4.5 units.

- **The dots are not square.** Width to height is 0.81, about 4 : 5. Measured
  as the distance from dot to dot in three photographs: 0.807 (Smial),
  0.810 (Multicherry), 0.813 (Brandtner). Fairly sure: the three agree within
  1 %, and the outline of the phone in the first has the right proportions
  within 0.5 %. In millimetres a dot with its gap is 0.365 × 0.455.
- **The border** is less sure, one dot more or less: the photographs show
  3.8 to 4.9 dots at the sides, 2.2 to 2.4 above and 3 below, if the lowest
  line of the text is the last row.
- `screen` is filled with the ground of the display with the light off, shown
  before the first frame arrives.
- The glass is not a rectangle: its upper edge is arched, the sides come in
  by 7 units towards the bottom, the corners are round. `screen_frame`
  covers what lies outside. Render it alone and draw it over the display
  after each frame, as the glare of the 2700. Its area is 70, 312, 340, 238.
  Without it the display is a plain rectangle; the dots are never covered.

Colours for `models/nhm5.kdl`, taken from the photographs and then adjusted
by eye:

| | light off | light on |
|---|---|---|
| ground | `#7b866a` | `#a9c53f` |
| dots | `#1f251c` | `#1c2a14` |

The ground with the light off is close to Brandtner (`#717a65`) and Beamish4
(`#6b7665`). With the light on no photograph helps: the one of Smial has it
on in daylight and shows `#5f7f4a`. The value here is that hue made as bright
as LEDs of 570 nm look in the dark.

## Three states

| state | how it is made | how it is drawn |
|---|---|---|
| idle | The file as it is. The light is off. | The whole front. |
| pressed | Every `opacity="0"` removed, except the one of `lit` (second command above). | Clipped to the touch area of the key that is held, over the idle sheet. |
| `lit` | The group `lit` alone, without its `opacity="0"` (third command). Transparent except for what shines. | Over the keys while the light of the phone is on, after the pressed key. |

**Pressed.** These keys travel. An oval shows a darker and slightly smaller
face in a darker rim. The slanted keys get a shadow on the side that goes
down: the menu key in the middle, `C` at its outer edge, the double key at
the end that is held. Each of these shadows fades out towards the edge of its
touch area, so that edge never shows. The power key gets lower.

The elements of the pressed look are the groups with `opacity="0"` inside the
`key_*` groups, after the artwork. None of them is in `lit`.

**Lit.** Two photographs with the light on show what it does, and `lit` does
no more:

- The keys stay as they are. There is no outline and no glow around them.
- Only digits, letters and signs are lit, green, `#35a51d`, and unevenly: the
  light comes from the middle of the phone. It is full on the middle column
  and on the letters beside it and gone at the outer digits, which stay in
  their dark print. In the lowest row only the "0" is lit. Two gradients
  across the keypad do that, `#light` and `#light_low`.
- The marks of `C` and of the double key are not lit, and the blue stroke
  stays.
- The light escapes in two places, as a thin broken line, `#a9e23c`: at the
  outer end of `C` and at the tips of the menu key.
- A hint of light lies in the gap below each oval, at a fifth of its
  strength. The photographs, taken in daylight, do not show it; it is what
  remains in the dark.

`lit` holds no ground and no shell. The light of the display is not in it:
that is the ground colour above, and it is much stronger than the keys.

## Colours and materials

| part | finish | colour |
|---|---|---|
| Shell and cover | Dark blue plastic | `#262c40`, towards the edges `#191d2b` |
| Seams, rims of the keys | | `#131724`; below each oval `#080a10`, wider, because the keys sit deep there |
| Band and bowl | Light grey plastic | `#cfd0c8`, from `#dcddd6` at the left to `#b9bab2` |
| Menu key, ovals | Silver | gradient `#f4f4ee` … `#a5a79f` (`#silver`) |
| `C` key, double key | Grey | gradient `#e2e3dc` … `#a9aba3` (`#grey_key`) |
| Stroke on the menu key | Blue print | `#2c9dc6` |
| Legends | Dark green print | `#1d4a38`. `C` is a round, open "C", evenly thick, with upright ends; the marks of the double key are angles that taper to points |
| Logotype | Matt silver on a dark grey plate | `#c6c8c2` on `#25272b`; the rim of the plate `#363940`, hardly seen |
| Power key | Black rubber | `#2a2d35`, lighter than the real one so that it shows on black |

The photographs show a blue that is greyer than this, `#3c4048` to `#464e58`,
and one that is darker and bluer, `#252938` (Beamish4). The value here is as
dark as the second and half way to the grey of the first: a dark phone with
blue in it.

## Vesuvius Red

`nhm5-red.svg` is the same phone in another cover, one of those that Nokia sold for it: its name is on the package of
the set of front and back. It is not drawn by hand. Change `nhm5.svg`, then make it again:

```sh
sed -e '3s/dark blue: front skin for nemu./Vesuvius Red: front skin for nemu. Made from nhm5.svg,/;3s/, See/, see/' \
    -e 's/#191d2b/#5e1636/;s/#262c40/#8c2140/;s/#2a3046/#962644/' -e 's/#1e2333/#741a35/;s/#1c2131/#6a1833/' \
    -e 's/#131724/#2b0a19/g;s/#0c0f19/#1e0711/g;s/#0b0e17/#1a0610/' nhm5.svg > nhm5-red.svg
```

| part | colour |
|---|---|
| Shell and cover | `#8c2140`, towards the edges `#5e1636`, which has some violet |
| Groove of the earpiece, slope to the display | `#741a35`, `#6a1833` |
| Seams, rims of the keys | `#2b0a19` |

Band, keys, logotype and power key are those of the blue one. The colours are measured in the middle of the shell on one
small picture of an original cover in a shop ([wexim.com](https://www.wexim.com/cgi-bin/shop/CS-3310-166-OR.html)), so
they may be a little off. It shows the paint shine violet where light falls on it; the drawing leaves that out. No free
photograph of this cover was found.

## Legends

There is no live text in the drawing, so it needs no fonts. The letters and the digits 2, 3, 4, 5, 8 and 0 are
outlines of Liberation Sans Bold (OFL 1.1), stretched: the letters are 16 units high and 22 wide (font size), the
digits 27.4 and 32.6. The rest is drawn: the 1 has no foot, 6 and 9 have straight slanted tails, the 7 a straight leg,
the star lies on its side, and the `#` leans.

Positions and sizes are measured: photographs were laid over the drawing by the centres of the twelve keys (0.8 units
off on average), and each sign put into the middle of the box that it fills in "Nokia 3310 Blue R7309170 (retouch).jpg".
"European Nokia 3310.jpg" has them within a unit or two of that. All eight groups of letters gave the same font size.

## Skin package

| field | value |
|---|---|
| `name` | `3310 Dark Blue`, `3310 Vesuvius Red` |
| `models` | `["NHM-5"]` |
| `size` | `[480, 1144]` |
| `screen` | `[72, 314, 336, 234]` |
| `layers` | `idle`; `overlay`: `screen_frame`, area `[70, 312, 340, 238]`; `pressed`; `lit`, area as `--query-all` says |
| `keys` | `menu`, `clear`, `up`, `down`, `end`, `0` to `9`, `star`, `hash`, with the areas above |

## Sources

Photographs from Wikimedia Commons. They were looked at and measured; nothing
of them is traced, embedded or copied.

| on Commons | author | licence | used for |
|---|---|---|---|
| Nokia 3310 blue R7309170 wp.jpg, and its "(retouch)" | Smial | FAL | All proportions: the straightest one. The dots. Place and shape of the legends. |
| Nokia 3310 blue.jpg | Michael Brandtner | public domain | Proportions, a second time. The dots, the display with the light off. |
| Nokia 3310 - Front.jpg | Beamish4 | CC BY-SA 4.0 | The blue, the display with the light off. |
| Nokia 3310 in hand.jpg | Asimzb | CC BY-SA 3.0 | The double key. |
| Nokia 3310 grey front.jpg | Multicherry | CC BY-SA 4.0 | Shapes, the dots. |
| Nokia 3310 grey top.jpg | Multicherry | CC BY-SA 4.0 | The power key: about half as wide as the phone, in the middle. |
| Nokia3310.jpg | Rtz | public domain | The light of the keys, and where it escapes. |
| European Nokia 3310.jpg | BosnaIHercegovinaYT | CC BY-SA 4.0 | The light of the keys: which marks are lit. The legends, a second time. |

The size of the real phone, 48 × 113 mm, is from Nokia's own page of 2000.
The outline, the band, the display and the keys lie within about 5 units of
the first photograph when the drawing is laid over it.

The logotype is that of "Nokia wordmark.svg" on Wikimedia Commons, which has it as public domain; it is a trademark of
Nokia. The plate is 4.8 times as wide as high in the photographs, 155 units wide here and in the middle, its upper edge
209 units below the top of the shell. The letters fill 92 to 93 % of its width.

## Where it leaves the real phone

- The power key stands 10 units above the shell. On the real phone it is
  flush with the top.
- The ovals are plain ellipses. The real keys of the outer columns are a
  little fatter at one end.
- The shell and the keys are flat colours with one gradient each, as in the
  2700 skin. The real cover falls away towards the sides and towards the
  display.

## Provenance

Drawn from scratch for nemu from the proportions of the real phone
(GPL-3.0-or-later, like the rest of the repository). The outlines of most legends are from
Liberation Sans, the logotype from Wikimedia Commons, see above; nothing else is
third-party artwork.
