package app.bubsie.mobile

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.SizeF
import android.view.View
import android.widget.RemoteViews
import kotlin.math.min

internal class DayStatsWidget : HomeWidget() {
    override val title = R.string.stats_widget
    override val usual = SizeF(276f, 102f)

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != NEXT) return super.onReceive(context, intent)
        val id = intent.data?.lastPathSegment?.toIntOrNull() ?: return
        val still = Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        HomeWidgets.setPage(context, id, HomeWidgets.page(context, id) + 1)
        moving = id.takeUnless { still }
        HomeWidgets.refresh(context)
        moving = null
        // Clears the page that left, so a launcher that restarts does not play the slide again.
        if (!still) Handler(Looper.getMainLooper()).postDelayed({ HomeWidgets.refreshSoon(context) }, 500)
    }

    override fun padding(context: Context, view: WidgetView, space: SizeF, style: Style): Float {
        val texts = style.stats(view).map { it.text }
        val shape = ThemeShape.find(style.shape)
        val painter = WidgetPainter(context, WidgetCore.design, 1f)
        fun plan(padding: Float) = StatsLayout.plan(space.width - 2 * padding, space.height - 2 * padding, texts.size, shape != null)
        fun saysWhen(plan: StatsLayout.Plan) = StatsLayout.fit(texts, plan.width, plan.height, shape, painter).lines > 0
        fun Sequence<Float>.prefer(test: (Float) -> Boolean) = filter(test).ifEmpty { this }
        return paddings
            .prefer { plan(it).height >= min(plan(0f).height, StatsLayout.READABLE_BLOB) }
            .prefer { plan(it).count == plan(0f).count }
            .prefer { it >= 3 }
            .prefer { saysWhen(plan(it)) }
            .first()
    }

    override fun build(frame: Frame, id: Int): RemoteViews {
        val page = HomeWidgets.page(frame.context, id)
        return build(frame, id, page, if (moving == id) page - 1 else page)
    }

    fun build(frame: Frame, id: Int, page: Int, from: Int): RemoteViews {
        val views = RemoteViews(frame.context.packageName, R.layout.day_stats)
        val stats = frame.stats
        val plan = StatsLayout.plan(frame.width, frame.height - frame.top, stats.size, frame.shape != null)
        val pages = stats.size - plan.count + 1
        val painter = frame.painter(min(pages, 2))
        val left = (plan.span - plan.usedWidth) / 2
        val top = frame.top + (frame.height - frame.top - plan.usedHeight) / 2
        val space = Box(left, top, plan.usedWidth, plan.usedHeight)
        frame.begin(views, painter)
        val blobs = blobs(frame, plan.width, plan.height, R.layout.stat_blob, painter)
        fun show(page: Int) = frame.group(plan.row, space, page.mod(pages).let { blobs.subList(it, it + plan.count) })
        fun moving(layout: Int, page: Int) = RemoteViews(frame.context.packageName, layout).apply { addView(R.id.moving, show(page)) }
        views.removeAllViews(R.id.page)
        if (from.mod(pages) != page.mod(pages)) {
            views.addView(R.id.page, moving(R.layout.page_out, from))
            views.addView(R.id.page, moving(R.layout.page_in, page))
        } else {
            views.addView(R.id.page, show(page))
        }
        val paged = pages > 1 && !frame.hidden
        val dotted = paged && frame.width >= StatsLayout.MIN_WIDTH_FOR_DOTS
        views.setViewVisibility(R.id.dots_area, if (dotted) View.VISIBLE else View.GONE)
        views.setViewVisibility(R.id.next_area, if (dotted) View.VISIBLE else View.GONE)
        views.setViewVisibility(R.id.next_anywhere, if (paged && !dotted) View.VISIBLE else View.GONE)
        if (!paged) return views
        val next = Intent(frame.context, DayStatsWidget::class.java).setAction(NEXT)
            .setData(Uri.parse("bubsie-stats://next/$id")).addFlags(Intent.FLAG_RECEIVER_FOREGROUND)
        val turn = PendingIntent.getBroadcast(frame.context, 0, next, PendingIntent.FLAG_IMMUTABLE)
        views.setOnClickPendingIntent(if (dotted) R.id.next else R.id.next_anywhere, turn)
        if (!dotted) return views
        val first = page.mod(pages)
        val height = frame.height - frame.top
        frame.image(views, R.id.dots) { painter.dots(stats, first until first + plan.count, it) }
        val dotsRight = plan.dots + StatsLayout.PILL
        frame.place(views, R.id.dots_area, Box(0f, frame.top, dotsRight, height))
        val touchRight = min(frame.width + frame.padding, dotsRight + (TimerLayout.TOUCH - StatsLayout.PILL) / 2)
        frame.place(views, R.id.next_area, Box(0f, frame.top, touchRight, height))
        return views
    }

    fun blobs(frame: Frame, width: Float, height: Float, layout: Int, painter: WidgetPainter): List<RemoteViews> {
        val fit = StatsLayout.fit(frame.stats.map { it.text }, width, height, frame.shape, painter)
        return frame.stats.mapIndexed { i, stat -> blob(frame, stat, fit.stats[i].takeIf { fit.textFits }, width, height, layout, painter) }
    }

    private fun blob(
        frame: Frame, stat: Stat, lines: List<StatsLayout.Line>?, width: Float, height: Float, layout: Int, painter: WidgetPainter,
    ) = RemoteViews(frame.context.packageName, layout).apply {
        val shape = frame.shape
        setImageViewBitmap(
            R.id.blob,
            if (shape == null) painter.blob(WidgetCore.design.shapes[stat.shape], width, height) else painter.blob(shape, width, height),
        )
        frame.tint(this, R.id.blob) { it.fill(stat.kind) }
        frame.image(this, R.id.words) {
            if (frame.hidden) painter.locked(stat.text.title.uppercase(), Type.LABEL, 12f, width - 12, false, it.muted, it.muted)
            else if (lines == null) painter.iconAndValue(stat.kind, stat.text.value, width, height, it)
            else painter.words(lines, it, it.ink(stat.kind))
        }
        val description = if (frame.hidden) frame.context.getString(R.string.widget_private) else stat.spoken
        setContentDescription(R.id.words, description)
    }

    companion object {
        private const val NEXT = "app.bubsie.mobile.NEXT_STATS"
        private var moving: Int? = null
    }
}
