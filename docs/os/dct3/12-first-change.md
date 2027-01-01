# Your first change

After this chapter you have changed a text in a real firmware image, added a small function of your own, and put a Java program on a 3410. You also know which sums must be right, and what the phone does if one is not.

Everything happens in Nemu, on copies. **Do not write a changed image to a real phone with this chapter alone.** A real phone checks more than Nemu does, see [the flash check](06-storage.md#the-flash-check-and-the-faid).

All runs here are of the 3310 firmware 5.79, done again on 2027-01-01. Where a mark says "run", this is meant.

## What you need

1. **Python 3**, for the two scripts that come with this handbook: [change-text.py](examples/change-text.py) and [beep-on-network.py](examples/beep-on-network.py).
2. **An image of the 3310 firmware 5.79**, a file that ends in `.fls`. Nokia's firmware is not part of Nemu. [The phones page](../../phones-as-data.md#firmware) says how Nemu takes it.
3. **A copy of [Nemu's source](https://github.com/depau/nemu)**. All commands of this chapter are for its main folder. This one builds the program that runs a phone in the terminal. Leave it out if you only use the app:

   ```sh
   cargo build --release -p nemu-family-dct3 --example nemu-boot-nhm5
   ```

### Cut off the settings first

An image of 2 MB is a copy of a whole chip. Its last part holds the settings of the phone it was read from: its language, its security code, perhaps its IMEI. In the image of 5.79 that is widely found, the language is Romanian, so a changed English text would never be seen. Keep only the program and the language pack:

```sh
head -c 1900544 full.fls > retail-5.79.fls
```

1900544 is 0x1D0000, the place where the settings begin. Nemu then makes settings for a new phone, in English. If your file has exactly this size, there are no settings in it and nothing is to cut.

## Another text

We rename the game "Snake II" to "Wormy II".

### Where the words live

The language pack begins at 0x140000 in this version and is a chain of chunks, see [chapter 6](06-storage.md#the-ppm-language-pack). The chunk `TEXT` has a block for each language, and the English one is called `ENGL`. In a block, first comes a table with the length of each text, then the texts, one after the other, with nothing between them [M: read in 5.79].

```text
0x140000  the language pack begins
0x142184  chunk TEXT
0x142438  block ENGL
0x144450  "Snake II"
```

Since nothing separates the texts, a new one must be as long as the old one. If it were longer, every text behind it would move, and the table would be wrong. The script refuses a longer text and fills a shorter one up with spaces.

Languages with letters beyond the Western European ones use two bytes for each letter. The script does not find texts in those.

### Change it

```sh
python3 docs/os/dct3/examples/change-text.py retail-5.79.fls wormy.fls "Snake II" "Wormy II"
```

It reads the first file, writes the second, and says [M: run of the script]:

```text
TEXT chunk at flash 0x142184
language ENGL at 0x142438
'Snake II' -> 'Wormy II' at flash 0x144450, 8 bytes, padded with 0 spaces
TEXT chunk sum now 0x9ae26a26
```

It also corrects the sum of the chunk. If the text is in several languages, it stops and lists them. Then add the one you want at the end of the command, such as `ENGL`.

### Look at it

**In the app:** if Nemu runs on a smartphone, first copy `wormy.fls` to its downloads. Then:

1. On the page **Phones**, press **Add a phone**, choose the Nokia 3310 and press **Next**.
2. Under "Which firmware?", press **Add firmware**, then **Choose files**, and pick `wormy.fls`. Without any firmware for the 3310, this step is called "Add its firmware" and has **Choose files** at once.
3. The list now has a "5.79" that says "Added by you", and it is chosen. Press **Next**, give the phone a name, and press **Add**.
4. Press **Start** on the card of the new phone. After about 20 seconds its home screen is there. Press the key under "Menu", then 8 for the games. The first one is "Wormy II" [H: seen in Nemu 0.8.0 for Android, 2027-01-01, and in the terminal].

Nemu names a firmware by its version only. If you add a second changed 5.79, both look the same in the list. The one you have just added is chosen, so give each phone a name that says what is in it.

**In the terminal:**

```sh
./target/release/examples/nemu-boot-nhm5 wormy.fls 20 sim 15000:menu 17000:8
```

This runs 20 seconds of the phone's time. `sim` puts a SIM card in. `15000:menu` presses the menu key after 15000 milliseconds, and `17000:8` the 8, which stands for the games. The display is printed each time it has changed, as blocks of text. The last one shows [H: run]:

```text
Wormy II
Space impact
Bantumi
```

The last lines of the output say how often the phone has restarted by itself. It must be `0 reboots`. The picture at the start of the game still says "Snake II", because it is a picture and not a text.

## The sums, and what checks them

Two kinds of sums are in the image, and the phone itself checks both. To see what happens, we broke each on purpose [H: runs of 70 seconds each, with and without a SIM card, with the same results]:

| What is wrong | What the phone does |
|---|---|
| a chunk was changed, and its sum was not | starts, restarts once after about 3 seconds, then an empty display. After 31 seconds "CONTACT SERVICE" |
| the program was changed, and its sum in neither place | the same |
| the sum of the program is different in its two places, 0x22 and 0x1CFFFA | the display stays empty from the start. After 31 seconds "CONTACT SERVICE" |
| only the flash check, the last 4 bytes at 0x1CFFFC | nothing. In Nemu the phone starts as usual. A real phone refuses, by the accounts in [chapter 6](06-storage.md#the-flash-check-and-the-faid) |

So there are three rules:

- **After a change in the language pack** correct the sum of the chunk. The sum of the program ends before the pack and stays as it is.
- **After a change in the program** write its sum into both places.
- **For a real phone** the flash check and the FAID come on top, see [chapter 6](06-storage.md#the-flash-check-and-the-faid).

How the sums are made: the one of a chunk adds up all its 32 bit words after the first and stands in the first. The one of the program adds up all 16 bit words from 0x24 to the start of the pack [H: both fit the untouched images of 5.79 and 6.39].

## A function of your own

The second example adds code: the phone beeps when it tells its user interface about the network. It needs three things from chapters 4 and 5: a place to hook into, a message to send, and room for the code. The script is only for 5.79, because the addresses are others in each version.

1. **The place.** All tasks report their events to the user interface, task 5, through one routine. At 0x2E880C it calls "send without waiting" [M: read in 5.79]. The script lets it call our function instead.
2. **The message.** Task 6 plays sounds. Its message is a block of 8 bytes: the address of a tone, the number of the tone, and 2 for "start" [M: read in 5.79, and tried]. Tone 13 is the one for a connected charger.
3. **The room.** From 0x32ED1C to the language pack at 0x340000 the flash of 5.79 is empty, 70 KB [M: read in 5.79].

What our function does, in words:

```text
remember the number of the event
send the event on, as before, and remember the result
if the event is 0x5399, the network:
    get a block of 8 bytes
    write the tone into it
    send it to task 6
return the result
```

Three details decide if this works:

- **Read the event before you send it.** After that the block belongs to task 5, which frees it.
- **Return what the caller expects.** This caller frees the block if the result is 0. With a wrong result the block would be freed twice or never.
- **Do not free your own message.** Task 6 does it.

```sh
python3 docs/os/dct3/examples/beep-on-network.py retail-5.79.fls beep.fls
```

It says `56 bytes at 0x32ed20, called from 0x2e880c, sum now 0x5d96` [M: run of the script].

**Hear it in the app:** add `beep.fls` as a firmware and make a new phone with it, as above. Leave **SIM card** and **Phone network** in its settings switched on, as they are in a new phone. The first sound, about 2 seconds after the start, is the phone's own: one without our change makes it too. Our two beeps follow about 5 and 7 seconds after the start [H: run with Nemu's network, and measured in the sound output of Nemu 0.8.0 for Android, 2027-01-01]. The program for the terminal has no network, so there the phone stays silent. The phone beeps again after each call and each sent text, when it reports the network anew, and calls, texts and the charger work as before [M: runs of the same change].

Two attempts taught us something. With the tones 0, 3 and 21 the message arrived but nothing was heard, and we do not know why. And a first version called the sending routine that waits, whose result means nothing. The script noticed that by itself, because it compares the old bytes before it writes. Do the same in yours.

## A Java program on the 3410

Here the firmware stays as it is. Nemu puts the program into the phone's own storage, where the phone would put it after a download ([chapter 8](08-software.md#java-on-the-3410)).

You need a program for MIDP 1.0, a `.jar` file, if possible with its `.jad`. We used the game [jtReversi](https://github.com/asalamon74/jtreversi) 0.87, GPL-2.0, which has 23 KB. It must be small: a real phone took downloads of at most 49 KB [M: the 3410 user guide and Nokia's Club Nokia pages], and a new phone in Nemu had 39 KB free [M: seen in the app with 5.06].

1. Start the 3410 in the app once, and then turn it off: open the panel at the right edge and press **Turn off**, twice.
2. On the card of the phone, press **Phone settings**, and there, under "Phone contents", **Apps**. The page shows how much is free.
3. Press **Add an app** and pick the `.jar`, together with the `.jad` if there is one. On Android, hold the first file until it is marked, tap the second, and press **Select**. The program is then in the list of the page.
4. Turn the phone on. Press the left soft key for the menu, then 8 for the applications, then the left soft key for "Select app.". The program is in the list. The left soft key opens its options, and once more the program itself [H: a test presses these keys with 5.06c, and the same was done by hand in Nemu 0.8.0 for Android, 2027-01-01].

For developers: the function is `install` in `crates/nemu-family-dct3/src/lib.rs`, which works only while the phone is off, and the test `a_hosts_midlet_lists_opens_and_draws` in `crates/nemu-family-dct3/tests/nhm2.rs` uses it.

## What this shows

The text shows that the words of the phone are data which you can change, if the sum is right. The function shows that a patch can use the phone's own system: it asks for memory and sends a message like any part of the firmware. The Java program shows that one does not always need a patch.

Keep the original image. Both scripts only read it.

## Sources and thanks

- The method for the sums is from the archived nokiafree threads of 2002 and 2003, and the form of the language pack from NokiaPort. Both are credited in [chapter 6](06-storage.md#sources-and-thanks). Thank you to everybody who worked this out with real phones, long before there were emulators.
- The places in 5.79, the two scripts and all runs are this project's own.
