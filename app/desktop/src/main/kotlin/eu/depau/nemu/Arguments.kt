package eu.depau.nemu

import java.io.File

val HELP = """
    Usage: $FOLDER [FIRMWARE] [--phone NAME [--model CODE]] [--card FILE] [--no-jit] [--quick-start]

      FIRMWARE        a file or folder with firmware, which is added to Nemu
      --phone NAME    open and start this phone, made if there is none of that name. Without it, Nemu
                      opens the list of phones
      --model CODE    what a new phone is, such as NHM-2 for the Nokia 3410. Without it, RM-561, the
                      Nokia 2700 classic
      --card FILE     put this image of a memory card in, made if it does not exist. Without --phone,
                      it goes into the phone that ran last, which starts
      --no-jit        run the phones slowly, without translating their code; to try if one misbehaves
      --quick-start   start without the startup tune
      --help          this text

    The phones are in ~/.local/share/$FOLDER on Linux, ~/Library/Application Support/$FOLDER on macOS, and
    %LOCALAPPDATA%\$FOLDER on Windows. F1 in the window shows the keys.
""".trimIndent()

/** What the command line asks for. */
data class Start(
    val firmware: File? = null,
    val phone: String? = null,
    val model: String? = null,
    val card: File? = null,
    val noJit: Boolean = false,
    val quickStart: Boolean = false,
)

/** Null for the help. Paths are seen from [folder]. */
fun parse(words: List<String>, folder: File): Start? {
    var start = Start()
    val left = words.iterator()
    fun next(option: String, what: String) = if (left.hasNext()) left.next() else throw Refused("$option needs $what")
    for (word in left) {
        start = when {
            word == "--help" || word == "-h" -> return null
            word == "--phone" -> start.copy(phone = next(word, "a name"))
            word == "--model" -> start.copy(model = next(word, "a code, such as NHM-2"))
            word == "--card" -> start.copy(card = folder.resolve(next(word, "a file")))
            word == "--no-jit" -> start.copy(noJit = true)
            word == "--quick-start" -> start.copy(quickStart = true)
            word.startsWith("-") -> throw Refused("unknown option $word, see --help")
            start.firmware != null -> throw Refused("more than one firmware folder, see --help")
            else -> start.copy(firmware = folder.resolve(word))
        }
    }
    if (start.model != null && start.phone == null) throw Refused("--model is for a new phone, which needs a name: --phone")
    return start
}
