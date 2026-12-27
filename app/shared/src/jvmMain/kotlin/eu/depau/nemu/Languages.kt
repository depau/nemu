package eu.depau.nemu

import java.util.Locale

/** What people say, or one name for Android and for computers. */
private val OTHERS = mapOf("zh-CN" to "Chinese (simplified)", "zh-HK" to "Chinese (Hong Kong)", "zh-TW" to "Chinese (traditional)", "tl" to "Tagalog", "bn" to "Bengali", "bn-BD" to "Bengali (Bangladesh)")

/** The name of a language, such as "en" or "zh-TW". */
internal fun languageName(tag: String): String = OTHERS[tag] ?: Locale.forLanguageTag(tag).getDisplayName(Locale.ENGLISH)

/** English first, which nearly every firmware has. */
internal fun languageNames(tags: List<String>) = tags.map(::languageName).sortedWith(compareBy({ !it.startsWith("English") }, { it }))
