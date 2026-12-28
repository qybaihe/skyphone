package com.skyphone.overlay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths
import javax.xml.parsers.DocumentBuilderFactory

/** Keeps values/ (English fallback) and values-zh/ in lockstep so a missing key or shifted format
 * argument fails in CI instead of crashing with UnknownFormatConversionException at runtime. */
class StringResourcesTest {
    private data class Entry(val text: String, val translatable: Boolean)

    private class Catalog(
        val strings: Map<String, Entry>,
        val plurals: Map<String, Map<String, String>>,
        val arrays: Map<String, List<String>>,
    )

    @Test
    fun englishAndChineseCatalogsHaveIdenticalKeys() {
        val en = load(resDir().resolve("values/strings.xml"))
        val zh = load(resDir().resolve("values-zh/strings.xml"))
        val expectedStrings = en.strings.filterValues { it.translatable }.keys
        assertEquals("string keys differ between values/ and values-zh/", expectedStrings, zh.strings.keys)
        assertEquals("plurals keys differ between values/ and values-zh/", en.plurals.keys, zh.plurals.keys)
        assertEquals("string-array keys differ between values/ and values-zh/", en.arrays.keys, zh.arrays.keys)
        for ((name, plural) in zh.plurals) {
            assertTrue("plurals/$name in values-zh must define quantity=\"other\"", "other" in plural)
        }
        for ((name, plural) in en.plurals) {
            assertTrue("plurals/$name in values/ must define quantity=\"other\"", "other" in plural)
        }
    }

    @Test
    fun placeholdersMatchAcrossLocalesInCountOrderAndType() {
        val en = load(resDir().resolve("values/strings.xml"))
        val zh = load(resDir().resolve("values-zh/strings.xml"))
        for ((name, entry) in en.strings) {
            val translated = zh.strings[name] ?: continue
            assertEquals("string/$name placeholders differ", placeholders(entry.text), placeholders(translated.text))
        }
        for ((name, quantities) in en.plurals) {
            val translated = zh.plurals.getValue(name)
            for ((quantity, text) in quantities) {
                val other = translated[quantity] ?: continue
                assertEquals(
                    "plurals/$name[$quantity] placeholders differ",
                    placeholders(text),
                    placeholders(other),
                )
            }
        }
        for ((name, items) in en.arrays) {
            val translated = zh.arrays.getValue(name)
            assertEquals("string-array/$name length differs", items.size, translated.size)
            items.forEachIndexed { index, text ->
                assertEquals(
                    "string-array/$name[$index] placeholders differ",
                    placeholders(text),
                    placeholders(translated[index]),
                )
            }
        }
    }

    @Test
    fun defaultEnglishStringsHaveNoHanCharactersAndChineseKeepsTranslations() {
        val en = load(resDir().resolve("values/strings.xml"))
        val zh = load(resDir().resolve("values-zh/strings.xml"))
        val han = Regex("\\p{IsHan}")
        for ((name, entry) in en.strings) {
            if (!entry.translatable) continue
            assertFalse("values/$name still contains Chinese: ${entry.text}", han.containsMatchIn(entry.text))
        }
        for ((name, entry) in zh.strings) {
            assertTrue("values-zh/$name must not be blank", entry.text.isNotBlank())
        }
    }

    @Test
    fun localesConfigMatchesResourceFoldersAndManifest() {
        val res = resDir()
        val resourceLocales = Files.list(res).use { stream ->
            stream.filter { Files.isRegularFile(it.resolve("strings.xml")) }
                .map { it.fileName.toString() }
                .toList()
        }.map { if (it == "values") "en" else it.removePrefix("values-") }.toSet()
        val declared = parse(res.resolve("xml/locales_config.xml"))
            .getElementsByTagName("locale")
            .let { nodes -> (0 until nodes.length).map { (nodes.item(it) as Element).getAttribute("android:name") } }
        assertEquals(setOf("en", "zh"), resourceLocales)
        assertEquals(resourceLocales, declared.toSet())
        assertEquals(declared.size, declared.toSet().size)
        val manifest = res.parent.resolve("AndroidManifest.xml").toFile().readText()
        assertTrue(manifest.contains("android:localeConfig=\"@xml/locales_config\""))
    }

    private fun resDir(): Path {
        var dir: Path? = Paths.get("").toAbsolutePath()
        while (dir != null) {
            for (relative in listOf("src/main/res", "app/src/main/res", "android/app/src/main/res")) {
                val candidate = dir.resolve(relative)
                if (Files.isRegularFile(candidate.resolve("values/strings.xml"))) return candidate
            }
            dir = dir.parent
        }
        error("Cannot locate android/app/src/main/res from ${Paths.get("").toAbsolutePath()}")
    }

    private fun parse(path: Path) = DocumentBuilderFactory.newInstance().apply {
        setFeature("http://apache.org/xml/features/disallow-doctype-decl", true)
        isNamespaceAware = false
    }.newDocumentBuilder().parse(path.toFile())

    private fun Element.childElements(tag: String): List<Element> =
        (0 until childNodes.length).mapNotNull { childNodes.item(it) as? Element }.filter { it.tagName == tag }

    private fun load(path: Path): Catalog {
        val root = parse(path).documentElement
        val strings = linkedMapOf<String, Entry>()
        val plurals = linkedMapOf<String, Map<String, String>>()
        val arrays = linkedMapOf<String, List<String>>()
        fun <T> putUnique(map: MutableMap<String, T>, kind: String, name: String, value: T) {
            assertFalse("duplicate $kind/$name in ${path.fileName}", map.containsKey(name))
            map[name] = value
        }
        for (element in root.childElements("string")) {
            val name = element.getAttribute("name")
            val translatable = element.getAttribute("translatable") != "false"
            putUnique(strings, "string", name, Entry(element.textContent, translatable))
        }
        for (element in root.childElements("plurals")) {
            val items = element.childElements("item").associate { it.getAttribute("quantity") to it.textContent }
            putUnique(plurals, "plurals", element.getAttribute("name"), items)
        }
        for (element in root.childElements("string-array")) {
            val items = element.childElements("item").map { it.textContent }
            putUnique(arrays, "string-array", element.getAttribute("name"), items)
        }
        return Catalog(strings, plurals, arrays)
    }

    /** Returns (argument index, conversion) pairs; unindexed specifiers are numbered left to right. */
    private fun placeholders(text: String): List<Pair<Int, Char>> {
        val spec = Regex("%(?:(\\d+)\\$)?[-#+ 0,(<]*\\d*(?:\\.\\d+)?([a-zA-Z%])")
        val out = mutableListOf<Pair<Int, Char>>()
        var next = 1
        var last = 0
        for (match in spec.findAll(text)) {
            val conversion = match.groupValues[2].single()
            if (conversion == '%' || conversion == 'n') continue
            val explicit = match.groupValues[1].toIntOrNull()
            val index = when {
                explicit != null -> explicit
                match.value.contains('<') -> last
                else -> next++
            }
            last = index
            out += index to conversion.lowercaseChar()
        }
        return out
    }
}
