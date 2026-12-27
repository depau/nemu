package eu.depau.nemu

import kotlin.concurrent.Volatile

/*
 * What takes the user's own things out of every text that leaves the device in a problem report. There are two
 * layers: first everything that looks like one, whatever it is, then the values that Nemu knows from
 * [keepSecret]. Where it is not clear, more goes than has to: a report that says less is still of use.
 *
 * Android has another engine for regular expressions than Java, which takes "[:" in a set for a name. So CensorTest
 * has to run there, too: ./gradlew :shared:connectedAndroidDeviceTest
 */

/** What a phone or the user has told Nemu, longest first, in small letters. Never in a report. */
@Volatile
private var secrets = emptyList<Pair<String, Regex>>()

/** Every value that the user gives the app, or that belongs to him, goes through here before it can stand in the
 *  text of an error: names of phones and other devices, identifiers, addresses, keys. Shorter than three
 *  characters it would be found everywhere. */
fun keepSecret(vararg values: String) {
    val known = secrets.map { it.first }
    val new = values.map { it.trim().lowercase() }.filter { it.length >= 3 && it !in known }.distinct()
    if (new.isEmpty()) return
    secrets = (secrets + new.map { it to Regex("""(?<!\w)${Regex.escape(it)}(?!\w)""", RegexOption.IGNORE_CASE) })
        .sortedByDescending { it.first.length }
}

/** The name of a phone, unless it is only the one of its model, and its identifiers. */
fun keepSecret(entry: Entry) {
    if (!entry.name.startsWith(entry.model.name)) keepSecret(entry.name)
    entry.identity.run { keepSecret(imei, bluetooth, bluetooth.replace(":", ""), serial, longSerial) }
}

internal fun forgetSecrets() {
    secrets = emptyList()
}

private const val GONE = "[REDACTED]"

/** Quoted by programs and not by people: `Result::unwrap()`, 'void a.b.C.d()'. */
private val CODE = Regex(
    """(?:Result|Option)::\w+\(\)|Err|Ok|None|Some|left (?:==|!=) right|(?:[\w.$]+(?:\[\])* )?(?:java|javax|kotlin|kotlinx|android|androidx|eu\.depau\.nemu)\.[\w.$]+(?:\([\w.$, \[\]]*\))?""",
)

/** From the first of these signs to the last one in a line, because a name can have one, too. */
private fun quoted(sign: String, outside: Boolean = false): Regex {
    val (open, close) = if (outside) """(?<!\w)$sign""" to """$sign(?!\w)""" else sign to sign
    return Regex("""$open(?:[^\n]*$close|[^\n]*)""")
}

private val QUOTES = listOf(quoted("`"), quoted("\""), quoted("'", outside = true), Regex("""[“„«][^\n]*[”“»]"""))
private val CODE_QUOTES = Regex("""([`"'])(${CODE.pattern})\1""")

private const val OCTET = """(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)"""

/** What a file is called by a user, not one of Nemu's sources. */
private const val ENDINGS = "nemu|jar|jad|mp3|amr|mid|midi|rtttl|wav|aac|m4a|ogg|jpe?g|png|gif|bmp|webp|heic|3gp|mp4|avi|txt|pdf|docx?|" +
    "vcf|vcs|vcard|vmg|ics|csv|nth|sis|zip|rar|7z|tar|gz|exe|img|iso|bin|fls|mcusw|ppm|image\\w*|json|kdl|svg"

private val RULES: List<Pair<Regex, (MatchResult) -> String>> = listOf<Pair<String, (MatchResult) -> String>>(
    // The reader of JSON says what it has read: contacts and messages, too.
    """JSON input:[\s\S]*""" to { "JSON input: $GONE" },
    // Among these the links that link a device: they have its key.
    """\b[a-z][a-z0-9+.-]*://[^\s"'()<>]+""" to { "${it.value.substringBefore("://")}://$GONE" },
    """\b(?:file|content|data|tel|sms|mailto|nemu):[^\s"'()<>]+""" to { "${it.value.substringBefore(':')}:$GONE" },
    """[\w.+-]+@[\w-]+(?:\.[\w-]+)+""" to { "[REDACTED_ADDRESS]" },
    // Bluetooth addresses, then those of networks, with their ports.
    """(?<![\w:])(?:[0-9a-f]{2}[-:]){5}[0-9a-f]{2}(?![\w:])""" to { "[REDACTED_ADDRESS]" },
    """[^\s(),"'/]*/?(?<![\d.])$OCTET(?:\.$OCTET){3}(?![\d.]\d)(?::\d{1,5})?""" to { "[REDACTED_HOST]" },
    """\[?(?<![\w:])(?:[0-9a-f]{1,4}:){7}[0-9a-f]{1,4}(?:%\w+)?(?![\w:])\]?(?::\d{1,5})?""" to { "[REDACTED_HOST]" },
    """\[?(?<![\w:])(?=[0-9a-f:]*\d)(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4}){0,6})?::(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4}){0,6})?(?:%\w+)?(?![\w:])\]?(?::\d{1,5})?""" to { "[REDACTED_HOST]" },
    """(?<![\w.-])(?:[a-z0-9-]+\.)+[a-z]{2,}(?:\s*\(\s*port\s+\d{1,5}\s*\)|:\d{1,5}(?!\d))""" to {
        // Kotlin's own places look the same: "Main.kt:12".
        if (Regex("""\.(?:kt|java|rs):\d+$""").containsMatchIn(it.value)) it.value else "[REDACTED_HOST]"
    },
    """(\bresolve[d]?\s+host\s+|UnknownHostException:\s+)["'`]?[^\s"'`:]+["'`]?""" to { it.groupValues[1] + "[REDACTED_HOST]" },
    // To where Java or Rust goes on after the name: it can have spaces.
    """(?<![^\s"'`(\[=,:])(?:/|~/|[a-z]:[\\/]|\\\\)[^\s/\\][^\n"'`<>]*?(?= \((?:No |Not |Is |Perm|Oper|Read|Too |File|Access|Inval|Dir|Dev|os error)|: |:\d|["'`<>\n]|$)""" to { "[REDACTED_PATH]" },
    """(?<![^\s"'`(\[=,:/\\])[^\s/\\"'`<>()\[\]:]+\.(?:$ENDINGS)(?!\w)""" to { "[REDACTED_FILE]" },
    // As a data class of Kotlin writes itself. The last one in a line goes to its last bracket.
    """\b(name|first|last|mails|webs|notes|origin|computer|network|label|title|text|message|body|number|numbers|phone|imei|bluetooth|serial|longSerial|address|host|path|from|to|key|code|device|secret|token|password)=(?:[^\n]*?)(?=, \w+=|\)[^)\n]*(?:\n|$)|\n|$)""" to { "${it.groupValues[1]}=$GONE" },
    """\b(imei|password|secret|token|pin|puk)(\s*:\s*)\S+""" to { it.groupValues[1] + it.groupValues[2] + GONE },
    // Phone numbers and identifiers, not places in the memory, which begin with 0x and are short.
    """(?<![\w.])(?:\+|\b|(?=\())(?:\d|\(\d+\))(?:[ ./()-]{0,2}\d){6,}(?!\w)""" to { "[REDACTED_NUMBER]" },
    """\b0x[0-9a-f]{9,}\b|(?<!\w)(?=[a-f]*\d)[0-9a-f]{12,}(?!\w)""" to { "[REDACTED_NUMBER]" },
).map { (pattern, by) -> Regex(pattern, RegexOption.IGNORE_CASE) to by }

/** A key as it is written for people and in links: long, with small and large letters and digits. */
private val KEY = Regex("""(?<![\w/+=-])[A-Za-z0-9+/_-]{32,}={0,2}""")

/** A text without what is the user's, and whether something that Nemu knew was still in it after the first layer:
 *  then a rule is missing. */
class Censored(val text: String, val missed: Boolean)

fun censor(raw: String): Censored {
    // Not a match for the rule about quotes any more.
    var text = CODE_QUOTES.replace(raw) { "‹${it.groupValues[2]}›" }
    for ((rule, by) in RULES) text = rule.replace(text, by)
    text = KEY.replace(text) { found ->
        found.value.takeUnless { key -> key.any(Char::isDigit) && key.any(Char::isLowerCase) && key.any(Char::isUpperCase) } ?: "[REDACTED_KEY]"
    }
    for (quote in QUOTES) text = quote.replace(text) { "“$GONE”" }
    var missed = false
    for ((_, secret) in secrets) text = secret.replace(text) {
        missed = true
        GONE
    }
    return Censored(text, missed)
}

fun String.censored() = censor(this).text
