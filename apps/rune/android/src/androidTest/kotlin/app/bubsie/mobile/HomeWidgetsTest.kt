package app.bubsie.mobile

import android.app.PendingIntent
import android.appwidget.AppWidgetProviderInfo.WIDGET_CATEGORY_HOME_SCREEN
import android.appwidget.AppWidgetProviderInfo.WIDGET_CATEGORY_KEYGUARD
import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.graphics.drawable.BitmapDrawable
import android.util.SizeF
import android.view.View
import android.view.View.MeasureSpec
import android.view.ViewGroup
import android.widget.Chronometer
import android.widget.FrameLayout
import android.widget.RemoteViews
import android.widget.TextView
import androidx.core.graphics.createBitmap
import androidx.core.view.children
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import kotlin.math.abs
import kotlin.math.roundToInt

@RunWith(AndroidJUnit4::class)
class HomeWidgetsTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val density = context.resources.displayMetrics.density
    private val now = System.currentTimeMillis()
    private val stats = DayStatsWidget()
    private val starter = TimerStarterWidget()
    private val care = CareWidget()
    private val careSizes = listOf(57 to 97, 63 to 660, 130 to 97, 276 to 97, 420 to 97, 130 to 320, 276 to 209, 349 to 209, 420 to 430, 349 to 660)
    private val statSizes = listOf(396 to 117, 349 to 140, 349 to 102, 276 to 102, 203 to 102, 130 to 102, 130 to 338, 130 to 220, 130 to 160, 90 to 64)
    private val starterSizes = listOf(396 to 117, 349 to 102, 276 to 102, 203 to 102, 130 to 102, 130 to 338, 130 to 220, 203 to 220, 203 to 64, 130 to 64)

    private fun facts(
        baby: String? = null, asleep: Boolean = false, pausedFeed: Boolean = false, dark: Boolean = false,
        theme: String = if (dark) "Dark" else "Light", now: Long = this.now,
    ): String {
        fun minutesAgo(minutes: Int) = now - minutes * 60_000L
        fun time(minutes: Int) = Instant.ofEpochMilli(minutesAgo(minutes)).toString()
        fun stat(kind: String, title: String, value: String, started: Int, ended: Int?, detail: String) = JSONObject()
            .put("kind", kind).put("title", title).put("value", value).put("finished_sleep_ms", 20_400_000L)
            .put("last", JSONObject().put("started", time(started)).put("ended", ended?.let(::time) ?: JSONObject.NULL).put("detail", detail))
        fun action(kind: String, name: String, variant: String, running: String, timer: JSONObject? = null) = JSONObject()
            .put("kind", kind).put("name", name).put("variant", variant).put("running", running)
            .put("instant", kind == "diaper").put("last", ID)
            .put("start", if (timer == null) "secret-scope/$kind/start" else JSONObject.NULL)
            .put("finish", "secret-scope/$kind/{id}/live/finish").put("undo", "secret-scope/$kind/{id}/undo")
            .put("timer", timer ?: JSONObject.NULL)
        fun timer(minutes: Int, seconds: Long?) = JSONObject().put("id", ID).put("started", minutesAgo(minutes))
            .put("elapsed_seconds", seconds ?: JSONObject.NULL).put("finish", "secret-scope/finish")
        return JSONObject().put("scope", "secret-scope").put("clock_offset_ms", 0).put("day", Instant.ofEpochMilli(now).atZone(ZoneId.systemDefault()).toLocalDate().toString())
            .put("theme", theme).put("baby", baby ?: JSONObject.NULL).put("several", baby != null)
            .put("stats", JSONArray(listOf(
                stat("feed", "Fed", "18 oz", 80, 62, "4 oz · Bottle"),
                stat("sleep", "Sleep", "5h 40m", 135, if (asleep) null else 85, if (asleep) "" else "slept 50m"),
                stat("diaper", "Diapers", "6", 120, 120, "Wet + Soiled"),
            )))
            .put("actions", JSONArray(listOf(
                action("feed", "Feed", "Breast · Right", "Feeding", if (pausedFeed) timer(20, 491) else null),
                action("sleep", "Sleep", "Crib", "Asleep", if (asleep) timer(84, null) else null),
                action("diaper", "Diaper", "Wet", "Feeding"),
            ))).toString()
    }

    private fun logged(saved: Boolean) = Tap("diaper", "secret-scope", Op.START, now, "tapped", "x", lasting = true, answer = saved)

    private fun themed(dark: Boolean, dpi: Int = context.resources.configuration.densityDpi): Context = context.createConfigurationContext(
        Configuration(context.resources.configuration).apply {
            densityDpi = dpi
            uiMode = uiMode and Configuration.UI_MODE_NIGHT_MASK.inv() or
                if (dark) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
        }
    )

    private fun build(
        widget: HomeWidget, facts: String?, size: Pair<Int, Int>, category: Int = WIDGET_CATEGORY_HOME_SCREEN,
        locked: Boolean = false, backdrop: Boolean = false, taps: List<Tap> = emptyList(), on: Context = context, now: Long = this.now,
        style: Style = Style(),
    ): RemoteViews {
        val hidden = !WidgetPolicy.showDetails(category, locked)
        val view = WidgetCore.view(facts, now, now, hidden)
        val frame = HomeWidgets.frame(
            on, widget, view, SizeF(size.first.toFloat(), size.second.toFloat()), style.copy(backdrop = backdrop, name = view.several), locked, category, 1,
        )
        return when (widget) {
            is DayStatsWidget -> widget.build(frame, 1, 0, 0)
            is CareWidget -> widget.build(frame, 1, taps)
            else -> starter.build(frame, taps)
        }
    }

    private fun lay(views: RemoteViews, size: Pair<Int, Int>, on: Context = context): View {
        val panel = views.apply(on, FrameLayout(on))
        lay(panel, size, on.resources.displayMetrics.density)
        return panel
    }

    private fun lay(panel: View, size: Pair<Int, Int>, density: Float = this.density) {
        val width = (size.first * density).roundToInt()
        val height = (size.second * density).roundToInt()
        panel.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY))
        panel.layout(0, 0, width, height)
    }

    private fun draw(panel: View): Bitmap =
        createBitmap(panel.width, panel.height).also { panel.draw(Canvas(it)) }

    private fun View.all(): Sequence<View> = sequenceOf(this) +
        ((this as? ViewGroup)?.children?.flatMap { it.all() } ?: emptySequence())

    private fun View.shown() = all().filter { view ->
        generateSequence(view) { it.parent as? View }.takeWhile { it !== this }.all { it.visibility == View.VISIBLE }
    }

    private fun bounds(root: View, view: View) = Rect(0, 0, view.width, view.height)
        .also { (root as ViewGroup).offsetDescendantRectToMyCoords(view, it) }

    private fun onMain(check: () -> Unit) = instrumentation.runOnMainSync(check)

    @Test fun nothingPrivateReachesALockedKeyguardOrUnknownHost() = onMain {
        val saved = facts(baby = "River", asleep = true, pausedFeed = true, theme = "Auto")
        val taps = listOf(true, false).map { answer -> listOf(logged(answer)) }
        for (widget in listOf(stats, starter, care)) for (size in listOf(349 to 124, 130 to 102, 349 to 220)) for (tap in taps) {
            val home = build(widget, saved, size, taps = tap)
            val panel = lay(home, size)
            val descriptions = panel.all().mapNotNull { it.contentDescription?.toString() }.joinToString()
            assertTrue(descriptions, descriptions.contains("River"))
            for ((category, locked) in listOf(
                WIDGET_CATEGORY_KEYGUARD to false, WIDGET_CATEGORY_KEYGUARD to true,
                WIDGET_CATEGORY_HOME_SCREEN to true, 0 to false, 0 to true,
            )) {
                // A host may reuse the views that were showing details.
                home.reapply(context, panel)
                build(widget, saved, size, category, locked, taps = tap).reapply(context, panel)
                lay(panel, size)
                for (view in panel.all()) {
                    assertFalse(view is Chronometer)
                    val text = "${view.contentDescription} ${(view as? TextView)?.text}"
                    for (secret in listOf("River", "18", "5h", "ago", "asleep", "Wet", "Bottle", "Breast", "Crib", "Logged", "Paused", "Not saved", "Still on")) {
                        assertFalse("$secret in $text", text.contains(secret))
                    }
                }
                val stranger = lay(build(widget, null, size, category, locked), size)
                assertTrue(draw(panel).sameAs(draw(stranger)))
            }
        }
    }

    @Test fun aLockedHomeScreenOffersToRefreshAndOtherHostsOpenBubsie() = onMain {
        val store = context.store()
        val before = store.getString("snapshot", null)
        fun tap(category: Int, locked: Boolean): PendingIntent {
            val view = WidgetCore.view(null, now, now, true)
            return HomeWidgets.frame(context, starter, view, SizeF(276f, 102f), Style(), locked, category, 1).tap
        }
        try {
            store.edit().putString("snapshot", "{\"scope\":\"x\"}").commit()
            val open = HomeWidgets.open(context)
            assertFalse(tap(WIDGET_CATEGORY_HOME_SCREEN, true) == open)
            assertEquals(open, tap(WIDGET_CATEGORY_HOME_SCREEN, false))
            assertEquals(open, tap(WIDGET_CATEGORY_KEYGUARD, true))
            assertEquals(open, tap(0, true))
            store.edit().putString("snapshot", "{}").commit()
            assertEquals(open, tap(WIDGET_CATEGORY_HOME_SCREEN, true))
        } finally {
            store.edit().putString("snapshot", before).commit()
        }
    }

    @Test fun aBackdropFillsTheWidgetAndKeepsItsContentOffTheEdges() = onMain {
        for ((widget, sizes) in listOf(stats to statSizes + (203 to 160), starter to starterSizes + (276 to 220), care to careSizes)) {
            for (size in sizes) for (baby in listOf(null, "River")) {
                val panel = lay(build(widget, facts(baby, asleep = true), size, backdrop = true), size)
                val whole = Rect(0, 0, panel.width, panel.height)
                assertEquals("$size", whole, bounds(panel, panel.findViewById(R.id.backdrop)))
                val style = Style(backdrop = true, name = baby != null)
                val dp = SizeF(size.first.toFloat(), size.second.toFloat())
                val view = WidgetCore.view(facts(baby, asleep = true), now, now, false)
                val space = (HomeWidgets.frame(context, widget, view, dp, style, false, WIDGET_CATEGORY_HOME_SCREEN, 1).padding * density).toInt()
                whole.inset(space - 1, space - 1)
                for (view in panel.shown().filter { it.id in listOf(R.id.blob, R.id.fill, R.id.baby_name, R.id.dots) }) {
                    val box = bounds(panel, view)
                    if (view.id == R.id.baby_name) box.set(box.left + view.paddingLeft, box.top + view.paddingTop, box.right - view.paddingRight, box.bottom - view.paddingBottom)
                    assertTrue("$size $baby $box $whole", whole.contains(box))
                }
            }
        }
    }

    @Test fun cellsShareAViewThatIsSmallerThanReported() = onMain {
        val gap = 8 * density
        for ((widget, sizes, cell) in listOf(
            Triple(stats, listOf(349 to 102, 130 to 338), R.id.blob), Triple(starter, starterSizes, R.id.fill),
        )) for (size in sizes) {
            // The Pixel launcher gives 4.6% less height than it reports.
            val real = size.first to (size.second * .954f).roundToInt()
            val panel = lay(build(widget, facts(asleep = true), size), real)
            val cells = panel.shown().filter { it.id == cell }.map { bounds(panel, it) }.toList()
            assertEquals("$size", 3, cells.size)
            for ((first, second) in cells.zipWithNext()) {
                val between = if (second.left > first.left) second.left - first.right else second.top - first.bottom
                assertEquals("$size", gap, between.toFloat(), 1.5f)
                assertEquals("$size", first.width().toFloat(), second.width().toFloat(), 1.5f)
                assertEquals("$size", first.height().toFloat(), second.height().toFloat(), 1.5f)
            }
            for (box in cells) assertTrue("$size $box", box.left >= 0 && box.top >= 0 && box.right <= panel.width && box.bottom <= panel.height)
        }
    }

    @Test fun everyButtonIsAtLeast44dpWhereItsCardIs() = onMain {
        val touch = (44 * density).toInt()
        val taps = listOf(emptyList(), listOf(logged(true)), listOf(logged(false)))
        for (size in starterSizes) for (backdrop in listOf(false, true)) for (taps in taps) {
            val panel = lay(build(starter, facts(asleep = true, pausedFeed = true), size, backdrop = backdrop, taps = taps), size)
            val card = panel.shown().first { it.id == R.id.card }
            val targets = panel.shown().filter { it.hasOnClickListeners() && it.id != android.R.id.background }.toList()
            assertEquals("$size", if (taps.any { it.answer == false }) 4 else 3, targets.size)
            for (target in targets) {
                assertTrue("$size ${target.width}", target.width >= minOf(touch, card.width) - 1)
                assertTrue("$size ${target.height}", target.height >= minOf(touch, card.height) - 1)
                assertNotNull(target.contentDescription)
            }
        }
        for (size in careSizes) for (backdrop in listOf(false, true)) for (taps in taps) {
            val panel = lay(build(care, facts(asleep = true, pausedFeed = true), size, backdrop = backdrop, taps = taps), size)
            for (target in panel.shown().filter { it.id == R.id.start || it.id == R.id.finish }) {
                val cell = (target.parent as View)
                assertTrue("$size ${target.width} x ${target.height}", target.width >= minOf(touch, cell.width) - 1 && target.height >= minOf(touch, cell.height) - 1)
                assertNotNull(target.contentDescription)
            }
        }
        for (size in statSizes.filter { it.first < 276 && it.second < 200 }) for (backdrop in listOf(false, true)) {
            val panel = lay(build(stats, facts(), size, backdrop = backdrop), size)
            val next = panel.shown().first { it.id == R.id.next }
            assertEquals(44 * density, next.width.toFloat(), 1.5f)
            val dots = bounds(panel, panel.shown().first { it.id == R.id.dots })
            assertTrue("$size", bounds(panel, next).contains(dots))
        }
    }

    @Test fun aTimerFromAnOldCopyShowsNoTime() = onMain {
        val size = 349 to 102
        fun clock(seen: Long): String {
            val view = WidgetCore.view(facts(asleep = true), now, seen, false)
            val frame = HomeWidgets.frame(context, starter, view, SizeF(349f, 102f), Style(), false, WIDGET_CATEGORY_HOME_SCREEN, 1)
            return lay(starter.build(frame, emptyList()), size).all().filterIsInstance<Chronometer>().single().text.toString()
        }
        assertTrue(clock(now), clock(now).startsWith("1:24:0"))
        assertEquals("—", clock(now - 31 * 60_000L))
    }

    @Test fun aPageChangeMovesOnlyWhenThePageDiffers() = onMain {
        val size = 203 to 102
        val view = WidgetCore.view(facts(), now, now, false)
        val frame = HomeWidgets.frame(context, stats, view, SizeF(203f, 102f), Style(), false, WIDGET_CATEGORY_HOME_SCREEN, 1)
        fun pages(page: Int, from: Int): List<List<String>> {
            val panel = lay(stats.build(frame, 1, page, from), size)
            return (panel.findViewById<ViewGroup>(R.id.page)).children.map { group ->
                val blobs = group.all().filter { it.id == R.id.words }.toList()
                // A page without a size is drawn blank, which looks like a blink.
                for (blob in blobs) assertTrue(blob.width > 0 && blob.height > 0 && group.visibility == View.VISIBLE)
                blobs.map { it.contentDescription.toString().substringBefore(',') }
            }.toList()
        }
        assertEquals(listOf(listOf("Fed", "Sleep")), pages(0, 0))
        assertEquals(listOf(listOf("Fed", "Sleep"), listOf("Sleep", "Diapers")), pages(1, 0))
        assertEquals(listOf(listOf("Sleep", "Diapers"), listOf("Fed", "Sleep")), pages(2, 1))
        assertEquals(listOf(listOf("Sleep", "Diapers")), pages(1, 1))
    }

    @Test fun pickerPreviewsShowTheWidgetsAsTheyAreNow() = onMain {
        val now = LocalDateTime.of(2026, 12, 29, 15, 0).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
        val stale = mutableListOf<String>()
        for (dark in listOf(false, true)) for ((widget, name, id) in listOf(
            Triple(stats, "day_stats_preview", R.drawable.day_stats_preview),
            Triple(starter, "timer_starter_preview", R.drawable.timer_starter_preview),
            Triple(care, "care_preview", R.drawable.care_preview),
        )) {
            val size = if (widget is CareWidget) 349 to 220 else 349 to 102
            val on = themed(dark, dpi = 320)
            val saved = facts(asleep = widget !is DayStatsWidget, dark = dark, now = now)
            val panel = lay(build(widget, saved, size, on = on, now = now), size, on)
            panel.all().filterIsInstance<Chronometer>().forEach { it.stop(); it.text = "24:18" }
            lay(panel, size, 2f)
            val drawn = draw(panel)
            context.openFileOutput("$name-${if (dark) "night" else "day"}.webp", Context.MODE_PRIVATE)
                .use { drawn.compress(Bitmap.CompressFormat.WEBP_LOSSLESS, 100, it) }
            val kept = (on.getDrawable(id) as BitmapDrawable).bitmap.copy(Bitmap.Config.ARGB_8888, false)
            assertEquals(drawn.width to drawn.height, kept.width to kept.height)
            var difference = 0L
            for (x in 0 until drawn.width step 3) for (y in 0 until drawn.height step 3) {
                val (a, b) = drawn.getPixel(x, y) to kept.getPixel(x, y)
                difference += abs(Color.red(a) - Color.red(b)) + abs(Color.green(a) - Color.green(b)) + abs(Color.blue(a) - Color.blue(b)) + abs(Color.alpha(a) - Color.alpha(b))
            }
            val average = difference.toFloat() / (drawn.width / 3 * (drawn.height / 3) * 4)
            if (average >= 2) stale += "$name ${if (dark) "night" else "day"} differs by $average"
        }
        assertEquals(emptyList<String>(), stale)
    }

    @Test fun contactSheet() = onMain {
        for (dark in listOf(false, true)) {
            val on = themed(dark)
            val saved = facts(asleep = true, pausedFeed = true, dark = dark)
            val usual = facts(dark = dark)
            val named = facts(baby = "River", dark = dark)
            val panels = statSizes.map { lay(build(stats, usual, it), it, on) } +
                statSizes.map { lay(build(stats, saved, it, backdrop = true), it, on) } +
                statSizes.take(5).map { lay(build(stats, named, it, backdrop = true), it, on) } +
                starterSizes.map { lay(build(starter, saved, it, taps = listOf(logged(true))), it, on) } +
                starterSizes.map { lay(build(starter, usual, it, taps = listOf(logged(false))), it, on) } +
                starterSizes.map { lay(build(starter, saved, it, backdrop = true, taps = listOf(logged(true))), it, on) } +
                starterSizes.take(5).map { lay(build(starter, named, it, backdrop = true), it, on) } +
                listOf(lay(build(stats, usual, 276 to 102, locked = true), 276 to 102, on), lay(build(starter, usual, 276 to 102, locked = true), 276 to 102, on))
            val sheet = createBitmap((1500 * density).toInt(), (3000 * density).toInt())
            val canvas = Canvas(sheet).apply { drawColor(if (dark) Color.rgb(74, 82, 76) else Color.rgb(163, 171, 155)) }
            var x = 0f
            var y = 0f
            var row = 0
            for (panel in panels) {
                if (x + panel.width > sheet.width) {
                    x = 0f
                    y += row + 16 * density
                    row = 0
                }
                canvas.drawBitmap(draw(panel), x, y, null)
                x += panel.width + 16 * density
                row = maxOf(row, panel.height)
            }
            context.openFileOutput("widgets-${if (dark) "dark" else "light"}.png", Context.MODE_PRIVATE)
                .use { sheet.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
    }

    @Test fun careSheet() = onMain {
        for (dark in listOf(false, true)) {
            val on = themed(dark)
            val saved = facts(asleep = true, dark = dark)
            fun panel(size: Pair<Int, Int>, style: Style = Style(), backdrop: Boolean = false) =
                lay(build(care, saved, size, backdrop = backdrop, on = on, style = style), size, on)
            val panels = careSizes.map { panel(it) } + listOf(
                panel(349 to 209, backdrop = true), panel(349 to 209, Style(colors = true), true), panel(349 to 209, Style(colors = true, shape = "seven_sided_cookie")),
                panel(349 to 209, Style(shape = "four_sided_cookie"), true), panel(349 to 209, Style(shape = "circle")),
                panel(57 to 97, Style(hidden = setOf("feed-button", "sleep-button", "diaper-button"))),
                panel(276 to 97, Style(hidden = setOf("feed-button", "sleep-stat", "diaper-stat", "diaper-button"))),
            )
            val sheet = createBitmap((1100 * density).toInt(), (1900 * density).toInt())
            val canvas = Canvas(sheet).apply { drawColor(if (dark) Color.rgb(54, 62, 56) else Color.rgb(163, 171, 155)) }
            var (x, y, row) = Triple(0f, 0f, 0)
            for (panel in panels) {
                if (x + panel.width > sheet.width) { x = 0f; y += row + 16 * density; row = 0 }
                canvas.drawBitmap(draw(panel), x, y, null)
                x += panel.width + 16 * density
                row = maxOf(row, panel.height)
            }
            context.openFileOutput("care-${if (dark) "dark" else "light"}.png", Context.MODE_PRIVATE)
                .use { sheet.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
    }

    @Test fun failureSheet() = onMain {
        val sizes = listOf(349 to 102, 203 to 102, 130 to 102, 130 to 64, 203 to 220)
        val sheet = createBitmap((1060 * density).toInt(), (480 * density).toInt())
        val canvas = Canvas(sheet)
        for ((row, dark) in listOf(false, true).withIndex()) {
            canvas.save()
            canvas.translate(0f, row * 240 * density)
            canvas.clipRect(0f, 0f, sheet.width.toFloat(), 240 * density)
            canvas.drawColor(if (dark) Color.rgb(28, 32, 30) else Color.rgb(163, 171, 155))
            var x = 10 * density
            val timer = Tap("sleep", "secret-scope", Op.FINISH, now - 60_000, ID, "x", lasting = false, answer = false)
            val taps = listOf(timer, logged(false).copy(kind = "feed"), logged(false).copy(at = now - 30 * 3_600_000L))
            for (size in sizes) {
                val panel = lay(build(starter, facts(asleep = true, dark = dark), size, taps = taps), size, themed(dark))
                canvas.drawBitmap(draw(panel), x, 10 * density, null)
                x += panel.width + 10 * density
            }
            canvas.restore()
        }
        context.openFileOutput("widgets-failed.png", Context.MODE_PRIVATE).use { sheet.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private companion object {
        const val ID = "00000000-0000-4000-8000-000000000001"
    }
}
