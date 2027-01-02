package app.bubsie.mobile

import kotlin.math.max
import kotlin.math.min

internal enum class Part { STAT, BUTTON }

internal data class Item(val kind: String, val part: Part) {
    val key get() = "$kind-${part.name.lowercase()}"
}

internal object CareLayout {
    private const val GAP = StatsLayout.GAP
    private const val WIDEST_BUTTON = 220f
    private const val TALLEST_BUTTON = 132f
    private const val SHORTEST_CAP = 96f
    const val SHORTEST_BUTTON = 60f
    private const val KEEP_ROWS = 1.4f

    class Plan(val rows: List<List<Item>>, val box: Box, val gap: Float) {
        val rowHeight = (box.height - GAP * (rows.size - 1)) / rows.size
        fun cellWidth(row: List<Item>) = (box.width - gap * (row.size - 1)) / row.size
    }

    private fun widthIn(row: List<Item>, width: Float) = (width - GAP * (row.size - 1)) / row.size

    private fun fits(part: Part, width: Float, height: Float) = when (part) {
        Part.STAT -> width >= 56 && height >= 54
        Part.BUTTON -> width >= 38 && height >= SHORTEST_BUTTON || width >= 120 && height >= 48
    }

    private fun area(part: Part, width: Float, height: Float, square: Boolean) = when (part) {
        Part.STAT -> StatsLayout.blob(width, height, square).let { (w, h) -> w * h }
        Part.BUTTON -> min(width, 160f) * min(height, TALLEST_BUTTON)
    }

    fun rows(width: Float, height: Float, items: List<Item>, square: Boolean): List<List<Item>> {
        val buttons = items.filter { it.part == Part.BUTTON }
        val withoutStats = (buttons.size downTo 1).map(buttons::take)
        return (listOf(items) + withoutStats).firstNotNullOfOrNull { best(width, height, it, square) }
            ?: listOf((buttons.ifEmpty { items }).take(1))
    }

    private fun best(width: Float, height: Float, items: List<Item>, square: Boolean): List<List<Item>>? {
        val (stats, buttons) = items.partition { it.part == Part.STAT }
        val options = buildList {
            add(listOf(items) to 1f)
            val byKind = items.groupBy { it.kind }.values.toList()
            add(byKind.flatten().map { listOf(it) } to 1f)
            if (stats.isNotEmpty() && buttons.isNotEmpty()) {
                add(listOf(stats, buttons) to KEEP_ROWS)
                add(byKind to 1f)
            }
        }
        fun score(rows: List<List<Item>>): Float? {
            val tall = (height - GAP * (rows.size - 1)) / rows.size
            return rows.minOf { row ->
                val wide = widthIn(row, width)
                row.minOf { if (fits(it.part, wide, tall)) area(it.part, wide, tall, square) else return null }
            }
        }
        return options.mapNotNull { (rows, weight) -> score(rows)?.let { rows to it * weight } }.maxByOrNull { it.second }?.first
            ?: items.chunked(2).takeIf { score(it) != null }
    }

    fun place(rows: List<List<Item>>, width: Float, height: Float, top: Float, square: Boolean, close: Boolean): Plan {
        val columns = rows.maxOf { it.size }
        val usedWidth = min(width, columns * WIDEST_BUTTON + GAP * (columns - 1))
        val blobs = rows.filter { row -> row.any { it.part == Part.STAT } }.map { widthIn(it, usedWidth) }
        val cap = if (blobs.isEmpty()) TALLEST_BUTTON else max(SHORTEST_CAP, StatsLayout.blob(blobs.min(), Float.MAX_VALUE, square).second)
        val gaps = GAP * (rows.size - 1)
        val usedHeight = min(height, cap * rows.size + gaps)
        val box = Box((width - usedWidth) / 2, top + (height - usedHeight) / 2, usedWidth, usedHeight)
        return Plan(rows, box, if (close && rows.size == 1) GAP / 2 else GAP)
    }
}
