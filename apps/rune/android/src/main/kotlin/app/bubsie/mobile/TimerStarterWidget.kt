package app.bubsie.mobile

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.text.TextPaint
import android.text.format.DateFormat
import android.text.format.DateUtils
import android.util.SizeF
import android.util.TypedValue
import android.view.View
import android.widget.RemoteViews
import androidx.core.content.edit
import androidx.core.graphics.ColorUtils
import org.json.JSONArray
import org.json.JSONObject
import java.time.Instant
import java.time.ZoneId
import java.util.Date
import java.util.UUID
import kotlin.math.min
import kotlin.math.roundToInt

internal class TimerStarterWidget : HomeWidget() {
    override val title = R.string.starter_widget
    override val usual = SizeF(276f, 102f)

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == TAP) intent.data?.let { tap(context, it) } else super.onReceive(context, intent)
    }

    override fun padding(context: Context, view: WidgetView, space: SizeF, style: Style): Float {
        fun plan(padding: Float) =
            TimerLayout.plan(space.width - 2 * padding, space.height - 2 * padding, view.actions.size, padding = padding)
        val unpadded = plan(0f)
        val clocks = clockWidths(context)
        return paddings.find { plan(it).keepsWhatFits(unpadded, clocks) } ?: 0f
    }

    // Android puts digits on whole pixels and thickens them for Bold text, so a clock can be wider than its font says.
    fun clockWidths(context: Context): List<Float> {
        val metrics = context.resources.displayMetrics
        val paint = TextPaint().apply {
            typeface = Typeface.SANS_SERIF
            if (Build.VERSION.SDK_INT >= 31) {
                val bolder = context.resources.configuration.fontWeightAdjustment
                if (bolder != Configuration.FONT_WEIGHT_ADJUSTMENT_UNDEFINED) {
                    typeface = Typeface.create(typeface, (typeface.weight + bolder).coerceIn(1, 1000), false)
                }
            }
            fontFeatureSettings = "tnum"
            textSize = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, TimerLayout.SMALLEST_CLOCK, metrics).roundToInt().toFloat()
        }
        return listOf(0L, 3_600, 36_000).map { paint.measureText(DateUtils.formatElapsedTime(it)) / metrics.density }
    }

    override fun build(frame: Frame, id: Int) = build(frame, taps(frame.context))

    fun build(frame: Frame, taps: List<Tap>): RemoteViews {
        val now = HomeWidgets.clock()
        val actions = frame.view.actions
        val plan = TimerLayout.plan(frame.width, frame.height - frame.top, actions.size, frame.top, frame.padding)
        val (first, last) = plan.buttons.first() to plan.buttons.last()
        val space = Box(first.left, first.top, last.right - first.left, last.bottom - first.top)
        val painter = frame.painter()
        val views = begin(frame, painter)
        val cells = actions.map { button(frame, it, taps, plan, painter, now) }
        views.removeAllViews(R.id.buttons)
        views.addView(R.id.buttons, frame.group(plan.row, space, cells, plan.gap))
        return views
    }

    fun begin(frame: Frame, painter: WidgetPainter) = RemoteViews(frame.context.packageName, R.layout.timer_starter).apply {
        frame.begin(this, painter)
        setImageViewResource(R.id.backdrop, if (frame.padding < 4) R.drawable.card_fill else R.drawable.backdrop_24)
    }

    fun button(frame: Frame, action: Action, taps: List<Tap>, plan: TimerLayout.Plan, painter: WidgetPainter, now: Long): RemoteViews {
        val face = if (frame.hidden) Face.Ready else TimerTaps.face(action, taps, frame.view.scope, now, frame.view.fresh)
        return if (face == Face.Ready) ready(frame, action, plan, painter) else card(frame, action, face, plan, painter, now)
    }

    private fun send(frame: Frame, op: Op, kind: String, event: String): PendingIntent {
        val data = Uri.Builder().scheme("bubsie-timer").authority(frame.view.scope.orEmpty())
            .appendPath(op.name).appendPath(kind).appendPath(event).build()
        val intent = Intent(frame.context, TimerStarterWidget::class.java).setAction(TAP).setData(data)
            .addFlags(Intent.FLAG_RECEIVER_FOREGROUND)
        return PendingIntent.getBroadcast(frame.context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
    }

    private fun ready(frame: Frame, action: Action, plan: TimerLayout.Plan, painter: WidgetPainter) =
        RemoteViews(frame.context.packageName, R.layout.timer_ready).apply {
            frame.tint(this, R.id.fill) { it.fill(action.kind) }
            frame.tint(this, R.id.edge) { edge(it, action.kind) }
            frame.image(this, R.id.words) {
                if (frame.hidden) painter.locked(action.name, Type.STRONG, 13f, plan.width - 8, plan.flat, it.muted, it.text)
                else painter.ready(action, plan, it)
            }
            val description = when {
                frame.hidden -> R.string.widget_private
                action.instant -> R.string.starter_log
                else -> R.string.starter_start
            }
            setContentDescription(R.id.start, frame.context.getString(description, action.name, action.variant))
            val sends = !frame.hidden && action.start != null
            setOnClickPendingIntent(R.id.start, if (sends) send(frame, Op.START, action.kind, NEW) else frame.tap)
        }

    private fun edge(colors: Palette, kind: String) =
        ColorUtils.compositeColors(ColorUtils.setAlphaComponent(colors.ink(kind), 0x99), colors.fill(kind))

    private fun card(
        frame: Frame, action: Action, face: Face, plan: TimerLayout.Plan, painter: WidgetPainter, now: Long,
    ): RemoteViews {
        val context = frame.context
        val layout = when {
            plan.wide -> R.layout.timer_card_wide
            plan.flat -> R.layout.timer_card_flat
            plan.compact -> R.layout.timer_card_tiny
            plan.largestDigits == 22 -> R.layout.timer_card_short
            else -> R.layout.timer_card
        }
        val card = RemoteViews(context.packageName, layout)
        val lost = face as? Face.Lost
        val logged = face is Face.Logged || lost != null
        frame.tint(card, R.id.fill) { it.raised }
        frame.tint(card, R.id.edge) { it.line }
        val back = face is Face.Running && face.failed || face is Face.Paused && face.failed
        val states = when {
            back -> listOf(context.getString(R.string.starter_still_on))
            face is Face.Logged -> listOf(face.variant)
            face is Face.Paused -> listOf(context.getString(R.string.starter_paused))
            face is Face.Lost -> context.times(face.at, now)
            else -> listOf(action.running)
        }
        val state = states.first()
        card.setContentDescription(R.id.card, if (face is Face.Running && !back) state else "${action.name}, $state")
        card.setViewVisibility(R.id.state, if (plan.labelled) View.VISIBLE else View.GONE)
        if (plan.labelled) frame.image(card, R.id.state) { painter.state(action.kind, states, plan, it) }
        if (plan.wide) frame.image(card, R.id.icon) { painter.icon(action.kind, 20f, it.ink(action.kind)) }
        if (Build.VERSION.SDK_INT >= 31) {
            if (plan.flat) card.setViewLayoutHeight(R.id.clock_area, plan.flatClock, TypedValue.COMPLEX_UNIT_DIP)
            else card.setViewLayoutHeight(R.id.done, plan.done, TypedValue.COMPLEX_UNIT_DIP)
        }
        card.setViewVisibility(R.id.clock, if (logged) View.GONE else View.VISIBLE)
        card.setViewVisibility(R.id.logged, if (logged) View.VISIBLE else View.GONE)
        when (face) {
            is Face.Running -> if (face.started == null) {
                card.setTextViewText(R.id.clock, "—")
                frame.color(card, R.id.clock, "setTextColor") { it.weak }
            } else {
                val base = SystemClock.elapsedRealtime() - (now - face.started).coerceAtLeast(0)
                card.setChronometer(R.id.clock, base, null, true)
                frame.color(card, R.id.clock, "setTextColor") { it.text }
            }
            is Face.Paused -> {
                // The same format a ticking Chronometer uses.
                card.setTextViewText(R.id.clock, DateUtils.formatElapsedTime(face.seconds))
                frame.color(card, R.id.clock, "setTextColor") { it.weak }
            }
            else -> {
                val word = context.getString(
                    when (lost?.op) {
                        null -> R.string.starter_logged
                        Op.UNDO -> R.string.starter_not_undone
                        else -> R.string.starter_not_saved
                    }
                )
                card.setContentDescription(R.id.card, "${action.name}, $word, $state")
                frame.image(card, R.id.logged) {
                    val split = lost != null && !plan.named && !plan.flat
                    val lines = if (split) word.split(' ') else listOf(word)
                    val ems = lines.maxOf { line -> painter.width(line, Type.STRONG, 1f) }
                    val size = if (split) plan.twoLineSize(ems) else plan.loggedSize(ems)
                    val icon = if (lost == null) "check" else "close"
                    if (plan.slim || size == null) painter.icon(icon, min(20f, plan.clockRoom), it.text, 2.3f)
                    else painter.label(lines.joinToString("\n"), size, it.text)
                }
            }
        }
        if (!plan.flat) {
            val padding = (plan.clockPadding * context.resources.displayMetrics.density).roundToInt()
            card.setViewPadding(R.id.clock_area, padding, 0, padding, 0)
        }
        card.setImageViewResource(R.id.done_fill, if (logged) R.drawable.done_edge else R.drawable.done_fill)
        frame.tint(card, R.id.done_fill) { if (logged) it.border else it.primary }
        val label = context.getString(
            when (face) {
                is Face.Lost -> R.string.starter_ok
                is Face.Logged -> R.string.starter_undo
                else -> R.string.starter_done
            }
        )
        frame.image(card, R.id.done_words) {
            val color = if (logged) it.ink else it.onPrimary
            if (plan.icons && lost == null) painter.icon(if (logged) "undo" else "check", 20f, color, 2.3f)
            else painter.label(label, 14f, color)
        }
        card.setContentDescription(R.id.finish, "$label, ${action.name}")
        val (op, event) = when (face) {
            is Face.Running -> Op.FINISH to face.id
            is Face.Paused -> Op.FINISH to face.id
            is Face.Logged -> Op.UNDO to face.id
            is Face.Lost -> Op.DISMISS to face.id
            Face.Ready -> return card
        }
        val tap = send(frame, op, action.kind, event)
        card.setOnClickPendingIntent(R.id.finish, tap)
        if (lost != null) card.setOnClickPendingIntent(R.id.card, tap)
        return card
    }

    companion object {
        private const val TAP = "app.bubsie.mobile.TIMER_TAP"
        private const val TAPS = "lasting-taps"
        private const val ACCOUNT = "account"
        private const val NEW = "new"

        private fun tap(context: Context, data: Uri) = synchronized(HomeWidgets) {
            val (name, kind, event) = data.pathSegments
            val view = HomeWidgets.view(context, false)
            val action = view.actions.find { it.kind == kind }
            val scope = view.scope.orEmpty()
            if (!context.locked() && scope == data.host.orEmpty() && action != null) {
                val taps = taps(context)
                val tap = TimerTaps.tap(action, taps, scope, Op.valueOf(name), event, HomeWidgets.clock()) { UUID.randomUUID().toString() }
                if (tap != null) {
                    keep(context, taps.filter { it.id != tap.id } + tap)
                    if (tap.op != Op.DISMISS) Controls.dispatch(context, tap.command)
                }
            }
            HomeWidgets.refresh(context)
        }

        fun answered(context: Context, command: String, done: Boolean): Unit = synchronized(HomeWidgets) {
            val taps = taps(context)
            if (taps.none { it.command == command }) return
            keep(context, taps.map { if (it.command == command) it.copy(answer = done) else it })
            HomeWidgets.refresh(context)
        }

        fun account(context: Context, account: String?): Unit = synchronized(HomeWidgets) {
            val store = HomeWidgets.store(context)
            val known = store.getString(ACCOUNT, null)
            if (known == account && account != null) return
            if (known == null && account != null) return store.edit { putString(ACCOUNT, account) }
            if (known == null && taps(context).isEmpty()) return
            store.edit(commit = true) { putString(ACCOUNT, account).remove(TAPS) }
            Controls.forget(context)
            HomeWidgets.refresh(context)
        }

        fun settle(context: Context) {
            val taps = taps(context)
            if (taps.isEmpty()) return
            val now = HomeWidgets.clock()
            val view = HomeWidgets.view(context, false)
            val kept = taps.filter { tap -> TimerTaps.needed(view.actions.find { it.kind == tap.kind }, tap, view.scope, now) }
            if (kept.size < taps.size) keep(context, kept)
            for (tap in kept) if (TimerTaps.overdue(tap, now) && !Controls.waiting(context, tap.command)) {
                Controls.dispatch(context, tap.command)
            }
        }

        fun next(context: Context, now: Long): Long? = taps(context).mapNotNull { TimerTaps.next(it, now) }.minOrNull()

        private fun Context.times(at: Long, now: Long): List<String> {
            fun day(time: Long) = Instant.ofEpochMilli(time).atZone(ZoneId.systemDefault()).toLocalDate()
            if (day(at) == day(now)) return listOf(DateFormat.getTimeFormat(this).format(Date(at)))
            val (day, time, short) = Triple(DateUtils.FORMAT_SHOW_WEEKDAY, DateUtils.FORMAT_SHOW_TIME, DateUtils.FORMAT_ABBREV_WEEKDAY)
            return listOf(day or time, day or time or short, day or short).map { DateUtils.formatDateTime(this, at, it) }
        }

        fun taps(context: Context): List<Tap> {
            val saved = JSONArray(HomeWidgets.store(context).getString(TAPS, "[]"))
            return List(saved.length()) { i ->
                val tap = saved.getJSONObject(i)
                Tap(
                    tap.getString("kind"), tap.getString("scope"), Op.valueOf(tap.getString("op")), tap.getLong("at"),
                    tap.getString("id"), tap.getString("command"), tap.getBoolean("lasting"),
                    if (tap.has("answer")) tap.getBoolean("answer") else null, tap.string("undo"), tap.string("variant"),
                )
            }
        }

        private fun keep(context: Context, taps: List<Tap>) = HomeWidgets.store(context).edit(commit = true) {
            val saved = JSONArray()
            for (tap in taps) saved.put(
                JSONObject().put("kind", tap.kind).put("scope", tap.scope).put("op", tap.op.name).put("at", tap.at)
                    .put("id", tap.id).put("command", tap.command).put("lasting", tap.lasting).put("answer", tap.answer)
                    .put("undo", tap.undo).put("variant", tap.variant)
            )
            putString(TAPS, saved.toString())
        }
    }
}
