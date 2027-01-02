package app.bubsie.mobile

import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

internal enum class Type(val weight: Int, val serif: Boolean = false, val tracking: Float = 0f) {
    VALUE(400, serif = true),
    LABEL(500, tracking = 0.05f),
    BODY(500),
    SMALL(400),
    STRONG(600),
}

internal fun interface Measure {
    fun width(text: String, type: Type, size: Float): Float
}

internal class StatText(
    val value: String, val title: String, val since: String?, val detail: String?, val running: Boolean,
)

internal object StatsLayout {
    const val GAP = 8f
    const val PILL = 12f
    const val NAME = 22f
    const val DOT = 6f
    const val DOT_GAP = 4f
    const val READABLE_BLOB = 40f
    const val MIN_WIDTH_FOR_DOTS = 70f
    private const val MIN_WIDTH = 72f
    private const val MIN_HEIGHT = 54f
    private const val TALLEST = 7 / 8f
    private const val FLATTEST = 4 / 3f

    class Plan(val count: Int, val row: Boolean, val width: Float, val height: Float, val span: Float) {
        val usedWidth get() = if (row) width * count + GAP * (count - 1) else width
        val usedHeight get() = if (row) height else height * count + GAP * (count - 1)
        val dots get() = (span + usedWidth) / 2 + GAP - 2
    }

    fun blob(width: Float, height: Float, square: Boolean): Pair<Float, Float> =
        if (square) min(width, height).let { it to it }
        else min(width, height * FLATTEST) to min(height, width / TALLEST)

    fun plan(width: Float, height: Float, total: Int, square: Boolean = false): Plan {
        for (count in total downTo 1) {
            val span = width - if (count < total && width >= MIN_WIDTH_FOR_DOTS) PILL + GAP - 2 else 0f
            val gaps = GAP * (count - 1)
            val best = listOf(true, false).map { row ->
                val cellWidth = if (row) (span - gaps) / count else span
                val cellHeight = if (row) height else (height - gaps) / count
                val (blobWidth, blobHeight) = blob(cellWidth, cellHeight, square)
                Plan(count, row, blobWidth, blobHeight, span)
            }.filter { count == 1 || it.width >= MIN_WIDTH && it.height >= MIN_HEIGHT }
                .maxByOrNull { it.width * it.height }
            if (best != null) return best
        }
        return Plan(0, true, 0f, 0f, width)
    }

    enum class Role { VALUE, TITLE, SINCE, DETAIL }

    class Line(
        val role: Role, val text: String, val type: Type, val size: Float,
        val height: Float, val width: Float, val margin: Float, val dot: Boolean = false,
    )

    private class Level(val size: Float, val lines: Int, val smallest: Float, val wrap: Boolean = false)

    class Fit(val lines: Int, val scale: Float, val stats: List<List<Line>>, val textFits: Boolean = true)

    private val levels = listOf(
        Level(24f, 2, .92f), Level(20f, 2, .92f), Level(24f, 1, .88f), Level(20f, 1, .88f),
        Level(20f, 1, .88f, wrap = true), Level(20f, 0, .8f),
    )

    fun fit(stats: List<StatText>, width: Float, height: Float, shape: ThemeShape?, measure: Measure) =
        if (shape == null) fit(stats, width, height, WidgetCore.design.shapes, measure)
        else fit(stats, width, height, measure, shape::half)

    fun fit(stats: List<StatText>, width: Float, height: Float, shapes: List<FloatArray>, measure: Measure) =
        fit(stats, width, height, measure) { half(it, shapes) }

    private fun fit(stats: List<StatText>, width: Float, height: Float, measure: Measure, half: (Float) -> Float): Fit {
        val largest = max(1f, min(1.5f, width / 114))
        for (level in levels) {
            var step = 0
            while (largest - step * .02f > level.smallest + 1e-3f) {
                val scale = largest - step++ * .02f
                val lines = stats.map { pick(it, level, scale, width, height, half, measure) }
                if (lines.all { fits(it, width, height, half) }) return Fit(level.lines, scale, lines)
            }
        }
        return Fit(0, .8f, stats.map { lines(it, levels.last(), .8f, false, measure) }, textFits = false)
    }

    private fun pick(
        stat: StatText, level: Level, scale: Float, width: Float, height: Float,
        half: (Float) -> Float, measure: Measure,
    ): List<Line> {
        val single = lines(stat, level, scale, false, measure)
        return if (level.wrap && !fits(single, width, height, half)) lines(stat, level, scale, true, measure) else single
    }

    private fun lines(stat: StatText, level: Level, scale: Float, wrap: Boolean, measure: Measure) = buildList {
        val value = level.size * scale
        add(Line(Role.VALUE, stat.value, Type.VALUE, value, value * 1.25f, measure.width(stat.value, Type.VALUE, value), 0f))
        val label = 12 * max(scale, .92f)
        val title = stat.title.uppercase()
        add(Line(Role.TITLE, title, Type.LABEL, label, label * 1.333f, measure.width(title, Type.LABEL, label), 0f))
        if (level.lines > 0 && stat.since != null) {
            val size = 13 * scale
            val at = if (stat.since.endsWith(" ago")) stat.since.lastIndexOf(' ') else stat.since.indexOf(' ')
            val parts = if (wrap && at > 0) listOf(stat.since.take(at), stat.since.drop(at + 1)) else listOf(stat.since)
            parts.forEachIndexed { i, text ->
                val dot = stat.running && i == 0
                val width = measure.width(text, Type.BODY, size) + if (dot) DOT + DOT_GAP else 0f
                val margin = if (i > 0) 0f else (if (level.size == 24f) 6 else 4) * scale
                add(Line(Role.SINCE, text, Type.BODY, size, size * 1.25f, width, margin, dot))
            }
        }
        if (level.lines > 1 && stat.detail != null && !stat.running) {
            val size = 12 * scale
            add(Line(Role.DETAIL, stat.detail, Type.SMALL, size, size * 1.25f, measure.width(stat.detail, Type.SMALL, size), 2f))
        }
    }

    private fun fits(lines: List<Line>, width: Float, height: Float, half: (Float) -> Float): Boolean {
        var y = (height - lines.sumOf { (it.height + it.margin).toDouble() }.toFloat()) / 2
        if (y < 4) return false
        for (line in lines) {
            y += line.margin
            val edge = min(half((y + line.height * .2f) / height), half((y + line.height * .78f) / height))
            y += line.height
            if (line.width / 2 > edge * width - 1.5f) return false
        }
        return true
    }

    private fun half(y: Float, shapes: List<FloatArray>) = shapes.minOf { (a, b, c, d, e, f, g, h) ->
        .5f - max(cut(y, a, e, d, h), cut(y, b, f, c, g))
    }

    private fun cut(y: Float, topX: Float, topY: Float, bottomX: Float, bottomY: Float) = when {
        y < topY -> curve(topX, (topY - y) / topY)
        y > 1 - bottomY -> curve(bottomX, (y - 1 + bottomY) / bottomY)
        else -> 0f
    }

    private fun curve(radius: Float, t: Float) = radius * (1 - sqrt(max(0f, 1 - t * t)))

    private operator fun FloatArray.component6() = this[5]
    private operator fun FloatArray.component7() = this[6]
    private operator fun FloatArray.component8() = this[7]
}
