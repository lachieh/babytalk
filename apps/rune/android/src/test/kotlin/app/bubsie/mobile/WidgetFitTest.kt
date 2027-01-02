package app.bubsie.mobile

import android.appwidget.AppWidgetProviderInfo.WIDGET_CATEGORY_HOME_SCREEN
import android.content.Context
import android.content.res.Configuration
import android.graphics.Rect
import android.os.Build
import android.util.SizeF
import android.view.View
import android.view.View.MeasureSpec
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.ImageView.ScaleType
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.math.roundToInt

// RemoteViews cannot resize a view before Android 12.
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [30, 34])
class WidgetFitTest {
    private class State(val timers: Map<String, JSONObject>, val taps: List<Tap>)
    private data class Phone(val dpi: Int, val text: Float = 1f, val bolder: Int = 0, val language: String = "en")

    private lateinit var context: Context
    private val stats = DayStatsWidget()
    private val starter = TimerStarterWidget()
    private val care = CareWidget()
    private val quiet = State(emptyMap(), emptyList())
    private val busy = listOf(
        State(mapOf("feed" to timer("24:18"), "sleep" to timer("1:24:05")), listOf(tap("diaper", Op.UNDO, false))),
        State(mapOf("feed" to timer("10:24:05", paused = true), "sleep" to timer("10:24:05")), listOf(tap("diaper", Op.START, true))),
        State(mapOf("sleep" to timer("1:24:05")), listOf(tap("feed", Op.START, false), tap("sleep", Op.FINISH, false), tap("diaper", Op.START, false))),
    )
    private val careSizes = listOf(57 to 97, 57 to 209, 63 to 660, 130 to 320, 276 to 209, 349 to 209, 349 to 430, 276 to 660, 349 to 660, 420 to 97, 420 to 430, 640 to 430)
    private val pixelLauncherSizes = listOf(396 to 117, 293 to 117, 190 to 117, 190 to 248, 349 to 97, 276 to 97, 203 to 97, 203 to 209, 130 to 97, 130 to 209)
    private val sizes = pixelLauncherSizes + listOf(140 to 97, 380 to 97, 276 to 84, 240 to 97, 182 to 248, 130 to 64, 90 to 97, 349 to 57)
    private val phones = listOf(
        Phone(400), Phone(420), Phone(450), Phone(480, bolder = 300), Phone(480, text = 1.15f), Phone(480, language = "bn"), Phone(560, text = 1.3f),
    )

    private fun timer(time: String, paused: Boolean = false): JSONObject {
        val seconds = time.split(':').fold(0L) { total, part -> total * 60 + part.toLong() }
        return JSONObject().put("id", "timer").put("started", NOW - seconds * 1000).put("elapsed_seconds", if (paused) seconds else JSONObject.NULL).put("finish", "finish")
    }

    private fun tap(kind: String, op: Op, saved: Boolean) =
        Tap(kind, "home", op, NOW, if (op == Op.FINISH) "timer" else kind, kind, lasting = op != Op.FINISH, answer = saved)

    @Before fun core() {
        HomeWidgets.clock = { NOW }
        WidgetCore.core = object : Core {
            override fun present(facts: String?, now: Long, seen: Long, hidden: Boolean) = facts!!
            override fun tokens() = sharedDesign
        }
        use(Phone(420))
    }

    private fun use(phone: Phone) {
        RuntimeEnvironment.setQualifiers("${phone.language}-${phone.dpi}dpi")
        val app = RuntimeEnvironment.getApplication()
        context = app.createConfigurationContext(Configuration(app.resources.configuration).apply {
            fontScale = phone.text
            if (Build.VERSION.SDK_INT >= 31) fontWeightAdjustment = phone.bolder
        })
    }

    private fun view(state: State): WidgetView {
        fun stat(kind: String, title: String, value: String, since: String, detail: String) = JSONObject().put("kind", kind).put("shape", 1)
            .put("title", title).put("value", value).put("since", since).put("detail", detail).put("running", false).put("spoken", title)
        fun action(kind: String, name: String, variant: String, running: String) = JSONObject().put("kind", kind).put("name", name).put("variant", variant)
            .put("running", running).put("instant", kind == "diaper").put("start", kind).put("undo", kind).put("timer", state.timers[kind] ?: JSONObject.NULL)
        val facts = JSONObject().put("scope", "home").put("baby", "River").put("several", true).put("current", true)
            .put("dark", JSONArray(listOf(false, false))).put("next", NOW + 3_600_000)
            .put("stats", JSONArray(listOf(
                stat("feed", "Fed", "18 oz", "1h 20m ago", "4 oz · Bottle"), stat("sleep", "Sleep", "5h 40m", "awake 1h 25m", "slept 50m"),
                stat("diaper", "Diapers", "6", "2h ago", "Wet + Soiled"),
            )))
            .put("actions", JSONArray(listOf(
                action("feed", "Feed", "Breast · Right", "Feeding"), action("sleep", "Sleep", "Crib", "Asleep"), action("diaper", "Diaper", "Wet", "Diaper"),
            )))
        return WidgetCore.view(facts.toString(), NOW, NOW, false)
    }

    private fun frame(widget: HomeWidget, size: SizeF, style: Style, state: State = quiet) =
        HomeWidgets.frame(context, widget, view(state), size, style, false, WIDGET_CATEGORY_HOME_SCREEN, 1)

    private fun lay(widget: HomeWidget, size: SizeF, style: Style, state: State): ViewGroup {
        val frame = frame(widget, size, style, state)
        val views = when (widget) {
            is DayStatsWidget -> widget.build(frame, 1, 0, 0)
            is CareWidget -> widget.build(frame, 1, state.taps)
            else -> starter.build(frame, state.taps)
        }
        val (width, height) = listOf(size.width, size.height).map { (it * context.resources.displayMetrics.density).roundToInt() }
        return (views.apply(context, FrameLayout(context)) as ViewGroup).apply {
            measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY))
            layout(0, 0, width, height)
        }
    }

    private fun View.shown(): List<View> = if (visibility != View.VISIBLE) emptyList() else
        listOf(this) + (this as? ViewGroup)?.let { group -> (0 until group.childCount).flatMap { group.getChildAt(it).shown() } }.orEmpty()

    private fun fits(view: View): Boolean {
        val width = view.width - view.paddingLeft - view.paddingRight + 1
        val height = view.height - view.paddingTop - view.paddingBottom + 1
        return when (view) {
            is TextView -> view.lineCount == 1 && view.layout.getLineWidth(0) <= width &&
                Rect().also { view.paint.getTextBounds("0", 0, 1, it) }.height() <= height
            is ImageView -> view.scaleType !in listOf(ScaleType.CENTER, ScaleType.MATRIX) ||
                view.drawable.run { intrinsicWidth <= width && intrinsicHeight <= height }
            else -> true
        }
    }

    private val parts = listOf(R.id.blob, R.id.words, R.id.icon, R.id.state, R.id.clock, R.id.logged, R.id.done_words)

    private fun partsSeenWhole(panel: View) = panel.shown().filter { it.id in parts && fits(it) }.groupingBy {
        val drawn = (it as? ImageView)?.drawable
        val kind = if (drawn != null && it.id == R.id.done_words && drawn.intrinsicWidth > drawn.intrinsicHeight * 1.1f) " in words" else ""
        context.resources.getResourceEntryName(it.id) + kind
    }.eachCount()

    private fun labelWidths(panel: View) = panel.shown().filter { it.id == R.id.state }.map { (it as ImageView).drawable.intrinsicWidth }

    @Test fun aBackdropKeepsEveryBlobClockAndWordThatFitsWithoutIt() {
        val lost = mutableListOf<String>()
        for (phone in phones) {
            use(phone)
            for ((width, height) in sizes + careSizes) for (name in listOf(false, true)) {
                val size = SizeF(width.toFloat(), height.toFloat())
                for ((widget, states) in listOf(stats to listOf(quiet), starter to busy + quiet, care to busy + quiet)) for ((i, state) in states.withIndex()) {
                    if (widget !== care && (width to height) !in sizes) continue
                    if (widget === starter && width < 130) continue
                    val panels = listOf(false, true).map { lay(widget, size, Style(it, name), state) }
                    val (plain, backed) = panels.map(::partsSeenWhole)
                    val less = plain.filter { (part, count) -> (backed[part] ?: 0) < count }
                    val at = "${widget.javaClass.simpleName} $size name=$name state=$i $phone"
                    if (less.isNotEmpty()) lost += "$at: $less became ${less.mapValues { backed[it.key] ?: 0 }}"
                    val (full, shown) = panels.map(::labelWidths)
                    if (full.zip(shown).any { (whole, part) -> part < whole * .88f }) lost += "$at: labels $full became $shown"
                }
            }
        }
        assertEquals("${lost.size} losses", "", lost.joinToString("\n"))
    }

    @Test fun aVeryShortCardShowsItsClockInsteadOfALabel() {
        val shown = lay(starter, SizeF(380f, 44f), Style(), busy[0]).shown().map { it.id }
        assertTrue(R.id.clock in shown)
        assertFalse(R.id.state in shown)
    }

    @Test fun aMessageOnACardIsNeverCutOff() {
        for ((width, height) in pixelLauncherSizes) for (backdrop in listOf(false, true)) for (name in listOf(false, true)) for (state in busy) {
            val panel = lay(starter, SizeF(width.toFloat(), height.toFloat()), Style(backdrop, name), state)
            val cut = panel.shown().filter { it.id == R.id.logged && !fits(it) }
            assertEquals("$width x $height backdrop=$backdrop name=$name", emptyList<View>(), cut)
        }
    }

    @Config(sdk = [34])
    @Test fun aBackdropLeavesAVisibleGapAndStillSaysWhen() {
        for ((width, height) in pixelLauncherSizes) for (name in listOf(false, true)) {
            val size = SizeF(width.toFloat(), height.toFloat())
            val at = "$width x $height name=$name"
            val gap = frame(starter, size, Style(backdrop = true, name = name)).padding
            assertTrue("$at: $gap", gap in (if (width == 130) 4f else 7f)..8f)
            fun saysWhen(backdrop: Boolean): Boolean {
                val frame = frame(stats, size, Style(backdrop, name))
                if (backdrop) assertTrue("$at: ${frame.padding}", frame.padding in 3f..8f)
                val plan = StatsLayout.plan(frame.width, frame.height - frame.top, 3)
                return StatsLayout.fit(frame.view.stats.map { it.text }, plan.width, plan.height, WidgetCore.design.shapes, frame.painter()).lines > 0
            }
            if (saysWhen(false)) assertTrue("$at lost its last line", saysWhen(true))
        }
    }

    private companion object {
        const val NOW = 1_800_000_000_000L
    }
}
