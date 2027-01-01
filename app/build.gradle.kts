plugins {
    alias(libs.plugins.multiplatform) apply false
    alias(libs.plugins.kotlin.jvm) apply false
    alias(libs.plugins.compose.compiler) apply false
    alias(libs.plugins.compose) apply false
    alias(libs.plugins.android.app) apply false
    alias(libs.plugins.android.library) apply false
    alias(libs.plugins.nucleus) apply false
}

/** The version of the release, as the workflows and packaging/arch read it too. */
val appVersion = Regex("versionName = \"(.*)\"").find(file("android/build.gradle.kts").readText())!!.groupValues[1]
extra["appVersion"] = appVersion

// With -Pnemu.channel=nightly, Nemu is another app, "Nemu Nightly", beside the release. Its version is like
// 0.8.0-nightly.20270102.e47b5e67, with the day and the name of the commit. Android and the packages for computers
// compare the number of commits instead, which every commit on main raises: packages only take three numbers.
val channel = providers.gradleProperty("nemu.channel").getOrElse("release")
require(channel in listOf("release", "nightly")) { "nemu.channel is release or nightly, not $channel" }
val nightly = channel == "nightly"
fun git(vararg words: String) = providers.exec {
    environment("TZ", "UTC")
    commandLine("git", *words)
}.standardOutput.asText.get().trim()
if (nightly) check(git("rev-parse", "--is-shallow-repository") == "false") { "a nightly build counts the commits and needs all of them" }
/** Empty for a release. */
extra["nightlyVersion"] = if (nightly) "$appVersion-nightly.${git("log", "-1", "--date=format-local:%Y%m%d", "--format=%cd.%h")}" else ""
extra["nightlyNumber"] = if (nightly) git("rev-list", "--count", "HEAD").toInt() else 0
