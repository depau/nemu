/*
 * The page "Licences and thanks" of the app: licences.json, with all that is really in this build. The projects whose
 * code was taken, and those that Nemu learned from, are in docs/credits.md; the crates come from Cargo, the
 * libraries for Kotlin from the POM files of what is on the classpath. So nothing has to be renewed by hand, and a
 * library whose licence is not known here stops the build.
 *
 * Who applies this sets before: "licences.target", for Rust; "licences.classpath", the name of a configuration; and
 * "licences.file", where to write. It must depend on what downloads the crates.
 */
import groovy.json.JsonOutput
import groovy.json.JsonSlurper
import java.io.ByteArrayOutputStream
import javax.inject.Inject
import javax.xml.parsers.DocumentBuilderFactory
import org.gradle.api.artifacts.component.ModuleComponentIdentifier
import org.gradle.api.artifacts.result.ResolvedComponentResult
import org.gradle.api.artifacts.result.ResolvedDependencyResult
import org.gradle.process.ExecOperations
import org.w3c.dom.Element

abstract class Licences @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:Input abstract val target: Property<String>
    @get:Internal abstract val root: DirectoryProperty

    /** What the crates are, and the texts that are not in them. */
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val sources: ConfigurableFileCollection
    @get:InputFiles @get:PathSensitive(PathSensitivity.NAME_ONLY) abstract val poms: ConfigurableFileCollection
    @get:OutputFile abstract val file: RegularFileProperty

    private val texts = LinkedHashMap<String, Int>()
    private fun text(text: String) = texts.getOrPut(text.replace("\r\n", "\n").trim('\n')) { texts.size }
    private fun textOf(name: String) = root.file("app/licences/$name.txt").get().asFile.readText()
    private fun shared(name: String) = text(textOf(name))

    private fun entry(name: String, licence: String, texts: List<Int>, what: String = "", links: List<String> = emptyList(), copyright: String = "") =
        mapOf("name" to name, "licence" to licence, "texts" to texts.distinct(), "what" to what, "links" to links, "copyright" to copyright)

    @TaskAction
    fun write() {
        val gpl = text(root.file("LICENSE").get().asFile.readText())
        val sections = listOf(section("Nemu", "", listOf(entry("Nemu", "GPL-3.0-or-later", listOf(gpl))))) + credits(gpl) +
            section("Libraries", "They are in the app as they are.", (crates() + libraries()).sortedBy { it["name"].toString().lowercase() })
        file.get().asFile.writeText(JsonOutput.toJson(mapOf("sections" to sections, "texts" to texts.keys)))
    }

    private fun section(title: String, about: String, entries: List<Map<String, Any>>) = mapOf("title" to title, "about" to about, "entries" to entries)

    /** docs/credits.md: sections with ##, entries with ###, and lines "- Link: …" in them. */
    private fun credits(gpl: Int): List<Map<String, Any>> {
        val credits = root.file("docs/credits.md").get().asFile
        if (!credits.exists()) {
            logger.warn("docs/credits.md is missing, and so are the credits in the app: do not publish this")
            return emptyList()
        }
        val fonts = root.file("app/shared/src/commonMain/composeResources/files/fira_sans_ofl.txt").get().asFile.readText()
        val ofl = text("This Font Software is licensed" + fonts.substringAfter("This Font Software is licensed"))
        fun parts(text: String, sign: String) = text.split(Regex("(?m)^$sign ")).let { it.first() to it.drop(1).map { part -> part.substringBefore('\n').trim() to part.substringAfter('\n') } }
        fun plain(text: String) = text.replace("`", "").replace(Regex("\\s+"), " ").trim()
        return parts(credits.readText(), "##").second.filter { it.first != "Libraries" }.map { (title, contents) ->
            val (about, entries) = parts(contents, "###")
            section(title, plain(about), entries.map { (name, lines) ->
                fun all(what: String) = lines.lines().filter { it.startsWith("- $what: ") }.map { it.substringAfter(": ") }
                val licence = all("Licence").first()
                // Of those that only taught us something there is nothing here that a licence could be for.
                val texts = if (title == "Thanks") emptyList() else if (licence.startsWith("GPL")) listOf(gpl) else if (licence.startsWith("OFL")) listOf(ofl) else if (licence.startsWith("MIT")) listOf(shared("MIT")) else if (licence.startsWith("Apache-2.0")) listOf(shared("Apache-2.0")) else throw GradleException("no text for the licence of $name")
                entry(name, licence, texts, plain(all("What").joinToString(" ")), all("Link"), all("Copyright").joinToString(" "))
            })
        }
    }

    private fun cargo(vararg arguments: String): String {
        val out = ByteArrayOutputStream()
        exec.exec {
            workingDir = root.get().asFile
            commandLine("cargo", *arguments)
            standardOutput = out
        }
        return out.toString()
    }

    private fun crates(): List<Map<String, Any>> {
        val used = cargo("tree", "--locked", "-p", "nemu-jni", "--target", target.get(), "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}")
            .lines().map { it.split(' ') }.filter { it.size > 1 }.map { it[0] to it[1].removePrefix("v") }.toSet()
        val all = JsonSlurper().parseText(cargo("metadata", "--locked", "--format-version", "1", "--filter-platform", target.get())) as Map<*, *>
        val found = (all["packages"] as List<*>).map { it as Map<*, *> }.filter { it["source"] != null && it["name"] to it["version"] in used }
        return found.map { crate ->
            val name = "${crate["name"]} ${crate["version"]}"
            val licence = crate["license"]?.toString() ?: throw GradleException("$name does not say its licence")
            val folder = File(crate["manifest_path"].toString()).parentFile
            val files = folder.walk().maxDepth(2).filter { it.isFile && it.extension != "rs" }.sortedBy { it.path }.toList()
            fun named(vararg starts: String) = files.filter { file -> starts.any { file.name.uppercase().startsWith(it) } }.map { text(it.readText()) }
            // Where there is a choice, the text that most have in common. Where some must be together, all.
            val chosen = if (" AND " in licence) licence else licence.replace(Regex("[()]"), "").split(Regex(" OR |/")).map { it.trim() }.sortedBy { !it.startsWith("Apache-2.0") }.first()
            val texts = when (chosen) {
                "Apache-2.0" -> listOf(shared("Apache-2.0")) + named("NOTICE")
                "Apache-2.0 WITH LLVM-exception" -> listOf(shared("Apache-2.0"), shared("LLVM-exception")) + named("NOTICE")
                else -> named("LICENSE", "LICENCE", "COPYING", "NOTICE").ifEmpty {
                    if (chosen != "MIT") throw GradleException("$name ($licence) has no text of its licence")
                    // Some for macOS come without it. It is always the same but for the names.
                    val who = (crate["authors"] as? List<*>)?.joinToString()?.ifEmpty { null } ?: "the authors of ${crate["name"]}"
                    listOf(text("Copyright (c) $who\n" + textOf("MIT").substringAfter('\n')))
                }
            }
            entry(name, licence, texts, "A library for Rust.", listOfNotNull(crate["repository"]?.toString()))
        } + entry("Rust", "MIT OR Apache-2.0", listOf(shared("Apache-2.0")), "The standard library of the language.", listOf("https://www.rust-lang.org"))
    }

    private fun libraries(): List<Map<String, Any>> {
        class Library(val group: String, val name: String, val version: String, val licence: String, val link: String, val who: String)
        fun Element.child(name: String): Element? = (0 until childNodes.length).map(childNodes::item).filterIsInstance<Element>().find { it.tagName == name }
        val all = poms.files.map { file ->
            val pom = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file).documentElement
            fun of(name: String) = (pom.child(name) ?: pom.child("parent")?.child(name))?.textContent?.trim().orEmpty()
            val licence = pom.child("licenses")?.child("license")?.child("name")?.textContent.orEmpty()
            // Those of Guava and dbus-java stand only in the POMs above their own. JNA is LGPL or Apache.
            val short = if ("Apache" in licence || of("groupId") in listOf("com.google.guava", "net.java.dev.jna")) "Apache-2.0" else if (Regex("(The )?MIT( License)?").matches(licence) || of("groupId") in listOf("com.github.hypfvieh", "org.slf4j")) "MIT" else licence
            val developers = pom.child("developers")?.getElementsByTagName("name")
            val who = (0 until (developers?.length ?: 0)).joinToString { developers!!.item(it).textContent.trim() }.ifEmpty { "the authors of ${of("artifactId")}" }
            Library(of("groupId"), of("artifactId"), of("version"), short, pom.child("url")?.textContent.orEmpty().trim(), who)
        }
        val entries = all.groupBy { it.group to it.licence }.map { (key, libraries) ->
            val (group, licence) = key
            val texts = when {
                licence == "Apache-2.0" -> listOf(shared("Apache-2.0"))
                licence == "MIT" && group == "io.sentry" -> listOf(shared("Sentry"), shared("Apache-2.0"))
                group == "com.abovevacant" -> listOf(shared("epitaph")) // a part of Sentry
                group == "dev.nucleusframework" && licence.startsWith("BSD") -> listOf(shared("ANGLE"))
                // With tao, which is Apache-2.0, and AccessKit, which is both.
                licence == "MIT" -> libraries.map { it.who }.distinct().map { text("Copyright (c) $it\n" + textOf("MIT").substringAfter('\n')) } +
                    if (group == "dev.nucleusframework") listOf(shared("Apache-2.0")) else emptyList()
                else -> throw GradleException("The licence \"$licence\" of ${libraries.map { "$group:${it.name}" }} is not known in licences.gradle.kts")
            }
            val what = libraries.groupBy { it.version }.map { (version, some) -> some.map { it.name }.sorted().joinToString() + " $version" }.joinToString("; ")
            entry(group, licence, texts, what, libraries.map { it.link }.filter { it.isNotEmpty() }.distinct().take(1))
        }
        // A program for a computer and a page bring what Android has already.
        if (all.none { it.group == "org.jetbrains.skiko" }) return entries
        val skia = entries + entry("Skia", "BSD-3-Clause and others", listOf(shared("Skia")), "Draws the windows. With FreeType, HarfBuzz, ICU, libpng, libjpeg-turbo, libwebp, zlib and Expat.", listOf("https://skia.org"))
        if ("wasm" in target.get()) return skia + entry("wasi-libc", "MIT and others", listOf(shared("musl"), shared("Apache-2.0")), "The C library below that of Rust, made from musl.", listOf("https://github.com/WebAssembly/wasi-libc"))
        return skia + entry("OpenJDK", "GPL-2.0-only WITH Classpath-exception-2.0", emptyList(), "The Java runtime. The texts of its licences are in the folder lib/runtime/legal of the program.", listOf("https://openjdk.org"))
    }
}

val classpath = extra["licences.classpath"].toString()
val libraries = configurations.detachedConfiguration().apply {
    isTransitive = false
    dependencies.addAllLater(provider { configurations.getByName(classpath).incoming.resolutionResult.rootComponent }.flatMap { it }.map { root ->
        val seen = LinkedHashSet<ResolvedComponentResult>()
        fun visit(component: ResolvedComponentResult) {
            if (seen.add(component)) component.dependencies.filterIsInstance<ResolvedDependencyResult>().forEach { visit(it.selected) }
        }
        visit(root)
        seen.mapNotNull { it.id as? ModuleComponentIdentifier }.map { project.dependencies.create("${it.group}:${it.module}:${it.version}@pom") }
    })
}

tasks.register<Licences>("licences") {
    val settings = project.extra
    target = settings["licences.target"].toString()
    val top = rootDir.resolve("..")
    root = top
    sources.from(
        top.resolve("Cargo.lock"), fileTree(top.resolve("crates")) { include("*/Cargo.toml") }, top.resolve("docs/credits.md"), top.resolve("LICENSE"), fileTree(rootDir.resolve("licences")),
        rootDir.resolve("shared/src/commonMain/composeResources/files/fira_sans_ofl.txt"), rootDir.resolve("licences.gradle.kts"),
    )
    poms.from(libraries)
    file = project.file(settings["licences.file"].toString())
}
