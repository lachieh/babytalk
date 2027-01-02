package app.bubsie.mobile

import android.app.KeyguardManager
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProviderInfo
import android.appwidget.AppWidgetProviderInfo.WIDGET_CATEGORY_HOME_SCREEN
import android.content.ComponentName
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.os.Bundle
import android.util.SizeF
import android.view.View
import android.view.View.MeasureSpec
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.ImageView
import androidx.core.graphics.ColorUtils
import androidx.core.graphics.createBitmap
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import kotlin.math.roundToInt

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "xhdpi")
class CareWidgetTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private val manager get() = AppWidgetManager.getInstance(context)
    private val care = CareWidget()
    private val kinds = listOf("feed", "sleep", "diaper")
    private val all = Part.entries.flatMap { part -> kinds.map { Item(it, part) } }
    private val asleep = mapOf("sleep" to 84)

    private val launcherSizes = listOf(
        57 to 97, 63 to 97, 82 to 97, 130 to 97, 203 to 97, 276 to 97, 349 to 97, 420 to 97,
        57 to 209, 130 to 209, 203 to 209, 276 to 209, 349 to 209, 420 to 209,
        57 to 660, 130 to 320, 203 to 320, 276 to 320, 349 to 320, 276 to 430, 349 to 430, 420 to 430, 640 to 430,
        130 to 660, 276 to 660, 349 to 660,
    )

    @Before fun core() {
        HomeWidgets.clock = { NOW }
        WidgetCore.core = object : Core {
            override fun tokens() = sharedDesign
            override fun present(facts: String?, now: Long, seen: Long, hidden: Boolean) = facts(emptyMap(), false, hidden)
        }
    }

    private fun facts(timers: Map<String, Int>, dark: Boolean, hidden: Boolean = false): String {
        fun stat(kind: String, shape: Int, title: String, value: String, since: String, detail: String) = JSONObject().put("kind", kind).put("shape", shape)
            .put("title", title).put("value", if (hidden) "—" else value).put("since", since).put("detail", detail).put("running", false).put("spoken", "$title, $value")
        fun action(kind: String, name: String, variant: String, running: String) = JSONObject().put("kind", kind).put("name", name).put("variant", variant)
            .put("running", running).put("instant", kind == "diaper").put("start", kind).put("undo", kind)
            .put("timer", timers[kind]?.let {
                JSONObject().put("id", "timer").put("started", NOW - it * 60_000L).put("elapsed_seconds", JSONObject.NULL).put("finish", "finish")
            } ?: JSONObject.NULL)
        return JSONObject().put("scope", if (hidden) JSONObject.NULL else "home").put("baby", if (hidden) JSONObject.NULL else "River").put("several", false).put("current", true)
            .put("dark", JSONArray(listOf(dark, dark))).put("next", NOW + 3_600_000)
            .put("stats", JSONArray(listOf(
                stat("feed", 1, "Fed", "18 oz", "1h 20m ago", "4 oz · Bottle"), stat("sleep", 2, "Sleep", "5h 40m", "awake 1h 25m", "slept 50m"),
                stat("diaper", 3, "Diapers", "6", "2h ago", "Wet + Soiled"),
            )))
            .put("actions", JSONArray(listOf(
                action("feed", "Feed", "Breast · Right", "Feeding"), action("sleep", "Sleep", "Crib", "Asleep"), action("diaper", "Diaper", "Wet", "Diaper"),
            ))).toString()
    }

    private fun lay(size: Pair<Int, Int>, style: Style, timers: Map<String, Int> = emptyMap(), dark: Boolean = false, locked: Boolean = false): ViewGroup {
        val view = WidgetView(JSONObject(facts(timers, dark, locked)), fresh = true)
        val frame = HomeWidgets.frame(
            context, care, view, SizeF(size.first.toFloat(), size.second.toFloat()), style, locked, WIDGET_CATEGORY_HOME_SCREEN, 1,
        )
        val (width, height) = size.toList().map { (it * context.resources.displayMetrics.density).roundToInt() }
        return (care.build(frame, 1, emptyList()).apply(context, FrameLayout(context)) as ViewGroup).apply {
            measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY))
            layout(0, 0, width, height)
        }
    }

    private fun View.shown(): List<View> = if (visibility != View.VISIBLE) emptyList() else
        listOf(this) + (this as? ViewGroup)?.let { group -> (0 until group.childCount).flatMap { group.getChildAt(it).shown() } }.orEmpty()

    private fun ViewGroup.boxes(vararg ids: Int) = shown().filter { it.id in ids }
        .map { view -> Rect(0, 0, view.width, view.height).also { offsetDescendantRectToMyCoords(view, it) } }

    private fun ViewGroup.count(id: Int) = shown().count { it.id == id }

    private val mixes = (1 until 64).map { bits -> all.filterIndexed { i, _ -> bits shr i and 1 == 1 } }
    private fun off(shown: List<Item>) = (all - shown.toSet()).map { it.key }.toSet()

    @Test fun everyMixFitsInsideEverySizeWithoutOverlapping() {
        for (size in launcherSizes) for (mix in mixes) {
            val panel = lay(size, Style(hidden = off(mix)))
            val at = "$size ${mix.map { it.key }}"
            val boxes = panel.boxes(R.id.blob, R.id.fill)
            assertTrue(at, boxes.isNotEmpty())
            for ((i, box) in boxes.withIndex()) {
                assertTrue("$at $box", box.left >= 0 && box.top >= 0 && box.right <= panel.width && box.bottom <= panel.height)
                for (other in boxes.drop(i + 1)) assertFalse("$at $box $other", Rect.intersects(box, other))
            }
        }
    }

    @Test fun nothingHiddenAppearsAndEverythingChosenDoesOnceThereIsRoom() {
        for (size in listOf(276 to 209, 349 to 209, 130 to 320, 276 to 660, 420 to 430)) for (mix in mixes) {
            val panel = lay(size, Style(hidden = off(mix)))
            val at = "$size ${mix.map { it.key }}"
            assertEquals(at, mix.count { it.part == Part.STAT }, panel.count(R.id.blob))
            assertEquals(at, mix.count { it.part == Part.BUTTON }, panel.count(R.id.start))
        }
    }

    @Test fun aSmallWidgetKeepsItsButtonsAsWideAsTimerStartersSmallest() {
        for (size in launcherSizes) {
            val panel = lay(size, Style(), asleep)
            assertTrue("$size", panel.boxes(R.id.fill).isNotEmpty())
            for (box in panel.boxes(R.id.fill)) {
                assertTrue("$size $box", box.width() >= 37 * 2 && box.height() >= 44 * 2)
            }
        }
        val one = lay(57 to 97, Style())
        assertEquals(0 to 1, one.count(R.id.blob) to one.count(R.id.start))
    }

    @Test fun aTotalOnOneCellStaysInsideItsBlob() {
        for (shape in listOf(null) + ThemeShape.all.map { it.key }) for (size in listOf(57 to 97, 63 to 660, 130 to 209)) {
            val panel = lay(size, Style(shape = shape, hidden = setOf("feed-button", "sleep-button", "diaper-button")))
            for (words in panel.shown().filter { it.id == R.id.words }) {
                val blob = (words.parent as ViewGroup).findViewById<View>(R.id.blob)
                val drawn = (words as ImageView).drawable
                assertTrue("$shape $size", drawn.intrinsicWidth <= blob.width && drawn.intrinsicHeight <= blob.height)
            }
        }
    }

    @Test fun oneCellOfTotalsTurnsThePageFromAnywhere() {
        val style = Style(hidden = setOf("feed-button", "sleep-button", "diaper-button"))
        val panel = lay(57 to 97, style)
        val next = panel.shown().first { it.id == R.id.next_anywhere }
        assertTrue(next.hasOnClickListeners() && next.width == panel.width)
        assertFalse(lay(130 to 97, style).shown().any { it.id == R.id.next_anywhere })
    }

    @Test fun theNameGivesWayToATimerThatNeedsItsRoom() {
        val onlySleep = off(listOf(Item("sleep", Part.BUTTON)))
        for (height in listOf(60, 80, 97)) {
            val panel = lay(57 to height, Style(name = true, hidden = onlySleep), asleep)
            val clock = panel.boxes(R.id.clock).single()
            assertTrue("$height $clock", clock.height() >= 18 * 2)
            assertEquals("$height", if (height == 97) 1 else 0, panel.count(R.id.baby_name))
        }
    }

    @Test fun fourItemsShareAGridBeforeAnyAreDropped() {
        for (mix in listOf(all.take(4), all.drop(2))) {
            val panel = lay(130 to 209, Style(name = true, hidden = off(mix)))
            assertEquals(mix.size, panel.count(R.id.blob) + panel.count(R.id.start))
        }
    }

    @Test fun totalsOnlyTurnPagesWhenTheyDoNotAllFit() {
        for ((size, shown) in listOf((57 to 209) to 3, (57 to 660) to 3, (203 to 97) to 3, (57 to 97) to 1, (130 to 97) to 1)) {
            for (backdrop in listOf(false, true)) {
                val panel = lay(size, Style(backdrop = backdrop, hidden = off(all.take(3))))
                assertEquals("$size $backdrop", shown, panel.count(R.id.blob))
            }
        }
    }

    @Test fun iconShapesKeepTheirProportions() {
        for (size in launcherSizes) for (shape in ThemeShape.all) {
            for (blob in lay(size, Style(shape = shape.key)).shown().filter { it.id == R.id.blob }) {
                val drawn = (blob as ImageView).drawable
                assertEquals("$size ${shape.key}", drawn.intrinsicWidth.toFloat(), drawn.intrinsicHeight.toFloat(), 1f)
            }
        }
    }

    @Test fun aShapeKnowsHowWideItIs() {
        val circle = ThemeShape.find("circle")!!
        assertEquals(.5f, circle.half(.5f), .01f)
        assertEquals(.3f, circle.half(.1f), .03f)
        assertTrue(ThemeShape.find("square")!!.half(.1f) > .38f)
        assertNull(ThemeShape.find("a shape from a later version"))
    }

    @Test fun themeColorsStayReadable() {
        for (dark in listOf(false, true)) {
            val colors = Palette.system(context, dark)
            fun check(at: String, text: Int, fill: Int, least: Double) =
                ColorUtils.calculateContrast(text, fill).let { assertTrue("$at dark=$dark $it", it >= least) }
            for (kind in kinds) {
                for ((name, text) in listOf("text" to colors.text, "ink" to colors.ink, "muted" to colors.muted)) check("$name on $kind", text, colors.fill(kind), 4.5)
                check("icon on $kind", colors.ink(kind), colors.fill(kind), 3.0)
            }
            check("done", colors.onPrimary, colors.primary, 4.5)
            check("card", colors.ink, colors.raised, 4.5)
            check("paused clock", colors.weak, colors.raised, 4.5)
        }
    }

    private fun place(): Int {
        val id = shadowOf(manager).createWidget(CareWidget::class.java, R.layout.timer_starter)
        manager.updateAppWidgetOptions(id, Bundle().apply {
            putInt(AppWidgetManager.OPTION_APPWIDGET_HOST_CATEGORY, WIDGET_CATEGORY_HOME_SCREEN)
            putParcelableArrayList(AppWidgetManager.OPTION_APPWIDGET_SIZES, arrayListOf(SizeF(349f, 220f)))
        })
        shadowOf(manager).addBoundWidget(id, AppWidgetProviderInfo().apply { provider = ComponentName(context, CareWidget::class.java) })
        HomeWidgets.redraw(context)
        return id
    }

    private fun placed(id: Int): ViewGroup {
        val style = HomeWidgets.style(context, id, HomeWidgets.view(context, context.locked()))
        return HomeWidgets.preview(context, care, id, SizeF(349f, 220f), style).apply(context, FrameLayout(context)) as ViewGroup
    }

    @Test fun theOldWidgetsPlacedCopiesBecomeThisOne() {
        assertEquals("app.bubsie.mobile.CareWidget", CareWidget::class.java.name)
        assertTrue(context.packageManager.queryBroadcastReceivers(android.content.Intent(AppWidgetManager.ACTION_APPWIDGET_UPDATE).setPackage(context.packageName), 0)
            .any { ComponentName(it.activityInfo.packageName, it.activityInfo.name) == ComponentName(context, CareWidget::class.java) })
        val widget = placed(place())
        assertEquals(3 to 3, widget.count(R.id.blob) to widget.count(R.id.start))
    }

    @Test fun choicesBelongToOneWidgetAndSurviveARestore() {
        val (first, second) = place() to place()
        val view = HomeWidgets.view(context, false)
        val style = Style(colors = true, shape = "arch", hidden = setOf("feed-stat", "sleep-button"))
        HomeWidgets.setStyle(context, first, view, style)
        HomeWidgets.redraw(context)
        assertEquals(2 to 2, placed(first).run { count(R.id.blob) to count(R.id.start) })
        assertEquals(3 to 3, placed(second).run { count(R.id.blob) to count(R.id.start) })
        HomeWidgets.restore(context, intArrayOf(first), intArrayOf(9001))
        assertEquals(style, HomeWidgets.style(context, 9001, view))
        assertEquals(Style(), HomeWidgets.style(context, first, view))
    }

    @Test fun aLockedWidgetShowsNoTotalOrTimer() {
        shadowOf(context.getSystemService(KeyguardManager::class.java)).setKeyguardLocked(true)
        val spoken = placed(place()).shown().mapNotNull { it.contentDescription?.toString() }
        assertTrue(spoken.isNotEmpty() && spoken.none { "18" in it || "5h" in it || "River" in it })
    }

    @Test fun theLastItemCannotBeTurnedOff() {
        val id = place()
        val intent = android.content.Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)
        val settings = Robolectric.buildActivity(WidgetSettings::class.java, intent).setup().get()
        fun View.every(): List<View> = listOf(this) + (this as? ViewGroup)?.let { g -> (0 until g.childCount).flatMap { g.getChildAt(it).every() } }.orEmpty()
        fun find(name: String) = settings.window.decorView.every().first { it.contentDescription == name && it.hasOnClickListeners() }
        for (name in listOf("Feed total", "Sleep total", "Diaper total", "Feed button", "Sleep button")) find(name).performClick()
        assertFalse(find("Diaper button").isEnabled)
        find("Arch").performClick()
        settings.window.decorView.every().filterIsInstance<android.widget.Button>().single().performClick()
        val saved = HomeWidgets.style(context, id, HomeWidgets.view(context, false))
        assertEquals(setOf("feed-stat", "sleep-stat", "diaper-stat", "feed-button", "sleep-button"), saved.hidden)
        assertEquals("arch", saved.shape)
    }

    @Test fun contactSheet() {
        for (dark in listOf(false, true)) {
            val panels = launcherSizes.map { lay(it, Style(backdrop = it.first % 2 == 0, colors = true), asleep, dark) } +
                listOf(276 to 209, 349 to 320).flatMap { size -> ThemeShape.all.map { lay(size, Style(shape = it.key, colors = true, backdrop = true), dark = dark) } } +
                listOf(57 to 97, 57 to 209).map { lay(it, Style(colors = true, shape = "circle", hidden = all.drop(3).map { it.key }.toSet()), dark = dark) } +
                listOf(listOf(0, 4), listOf(0, 1, 2, 5), listOf(0, 3), listOf(0, 1, 3, 4)).flatMap { mix ->
                    listOf(276 to 97, 276 to 209).map { lay(it, Style(colors = true, hidden = off(mix.map(all::get))), asleep, dark) }
                } +
                listOf(57 to 209, 57 to 660, 203 to 97).map { lay(it, Style(colors = true, hidden = off(all.take(3))), dark = dark) } +
                listOf(all.take(4), all.drop(2)).map { lay(130 to 209, Style(colors = true, name = true, hidden = off(it)), asleep, dark) } +
                listOf(57 to 60, 57 to 97).map { lay(it, Style(colors = true, name = true, hidden = off(listOf(all[4]))), asleep, dark) }
            val sheet = createBitmap(3600, 9600)
            val canvas = Canvas(sheet).apply { drawColor(if (dark) Color.rgb(54, 62, 56) else Color.rgb(163, 171, 155)) }
            var (x, y, row) = Triple(20, 20, 0)
            for (panel in panels) {
                if (x + panel.width > sheet.width) { x = 20; y += row + 30; row = 0 }
                canvas.save(); canvas.translate(x.toFloat(), y.toFloat()); panel.draw(canvas); canvas.restore()
                x += panel.width + 30
                row = maxOf(row, panel.height)
            }
            val used = Bitmap.createBitmap(sheet, 0, 0, sheet.width, minOf(sheet.height, y + row + 20))
            File("build/care-${if (dark) "dark" else "light"}.png").outputStream().use { used.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
    }

    private companion object {
        const val NOW = 1_800_000_000_000L
    }
}
