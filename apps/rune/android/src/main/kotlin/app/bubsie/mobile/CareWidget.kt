package app.bubsie.mobile

import android.content.Context
import android.os.Build
import android.util.SizeF
import android.widget.RemoteViews

/** Launchers know widgets by class name, so this one keeps the name of the widget it replaced. */
internal class CareWidget : HomeWidget() {
    override val title = R.string.care_widget
    override val usual = SizeF(276f, 220f)
    override val smallest = SizeF(57f, 80f)
    private val stats = DayStatsWidget()
    private val starter = TimerStarterWidget()

    private fun items(view: WidgetView, style: Style) =
        (view.stats.map { Item(it.kind, Part.STAT) } + view.actions.map { Item(it.kind, Part.BUTTON) })
            .filter { it.key !in style.hidden }

    private fun looksLikeDayStats(items: List<Item>, width: Float, height: Float, square: Boolean) =
        items.all { it.part == Part.STAT } && (
            StatsLayout.plan(width, height, items.size, square).count == items.size ||
                CareLayout.rows(width, height, items, square).flatten().size < items.size
            )

    private class Cells(val plan: CareLayout.Plan, private val whole: CareLayout.Plan, private val square: Boolean) {
        fun card(row: List<Item>) = TimerLayout.Plan(
            true, plan.gap, plan.cellWidth(row), plan.rowHeight, emptyList(),
            Box(0f, 0f, whole.cellWidth(row), whole.rowHeight), Build.VERSION.SDK_INT >= 31,
        )

        private val stats = plan.rows.filter { row -> row.any { it.part == Part.STAT } }
        private val buttons = plan.rows.filter { row -> row.any { it.part == Part.BUTTON } }
        val blob = stats.minOfOrNull(plan::cellWidth)?.let { StatsLayout.blob(it, plan.rowHeight, square) }

        fun keepsWhatFits(roomier: Cells, clocks: List<Float>) =
            buttons.all {
                card(it).keepsWhatFits(roomier.card(it), clocks) &&
                    plan.cellWidth(it) >= minOf(roomier.plan.cellWidth(it), ROOM_FOR_DONE)
            }
    }

    private fun cells(width: Float, height: Float, top: Float, padding: Float, items: List<Item>, square: Boolean): Cells {
        val rows = CareLayout.rows(width + 2 * padding, height + 2 * padding, items, square)
        val whole = CareLayout.place(rows, width + 2 * padding, height + 2 * padding, 0f, square, close = false)
        val close = padding > 0 && rows.any { whole.cellWidth(it) < 56 }
        return Cells(CareLayout.place(rows, width, height, top, square, close), whole, square)
    }

    override fun padding(context: Context, view: WidgetView, space: SizeF, style: Style): Float {
        val items = items(view, style)
        val shape = ThemeShape.find(style.shape)
        if (looksLikeDayStats(items, space.width, space.height, shape != null)) return stats.padding(context, view, space, style)
        val painter = WidgetPainter(context, WidgetCore.design, 1f)
        val texts = style.stats(view).map { it.text }
        fun cells(padding: Float) =
            cells(space.width - 2 * padding, space.height - 2 * padding, 0f, padding, items, shape != null)
        fun lines(cells: Cells) = cells.blob?.let { (width, height) ->
            StatsLayout.fit(texts, width, height, shape, painter).run { if (textFits) minOf(lines, 1) else -1 }
        } ?: 0
        val unpadded = cells(0f)
        val said = lines(unpadded)
        val clocks = starter.clockWidths(context)
        return paddings.find { cells(it).run { keepsWhatFits(unpadded, clocks) && lines(this) >= said } } ?: 0f
    }

    override fun build(frame: Frame, id: Int): RemoteViews = build(frame, id, TimerStarterWidget.taps(frame.context))

    fun build(frame: Frame, id: Int, taps: List<Tap>): RemoteViews {
        val items = items(frame.view, frame.style)
        val (fullWidth, fullHeight) = frame.width + 2 * frame.padding to frame.height - frame.top + 2 * frame.padding
        if (looksLikeDayStats(items, fullWidth, fullHeight, frame.shape != null)) return stats.build(frame, id)
        val cells = cells(frame.width, frame.height - frame.top, frame.top, frame.padding, items, frame.shape != null)
        val plan = cells.plan
        val painter = frame.painter(drawn = plan.box.height)
        val views = starter.begin(frame, painter)
        val now = HomeWidgets.clock()
        val blobs = cells.blob?.let { (width, height) -> stats.blobs(frame, width, height, R.layout.stat_cell, painter) }.orEmpty()
        val kinds = frame.stats.map { it.kind }
        val rows = plan.rows.map { row ->
            val card = cells.card(row)
            row.map { item ->
                if (item.part == Part.STAT) blobs[kinds.indexOf(item.kind)]
                else starter.button(frame, frame.view.actions.first { it.kind == item.kind }, taps, card, painter, now)
            }
        }
        val content = if (rows.size == 1) frame.group(true, plan.box, rows[0], plan.gap)
        else frame.group(false, plan.box, rows.map { row ->
            RemoteViews(frame.context.packageName, R.layout.widget_strip).apply { row.forEach { addView(R.id.strip, it) } }
        })
        views.removeAllViews(R.id.buttons)
        views.addView(R.id.buttons, content)
        return views
    }

    private companion object {
        const val ROOM_FOR_DONE = 50f
    }
}
