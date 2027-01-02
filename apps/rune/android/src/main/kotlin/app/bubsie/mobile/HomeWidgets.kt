package app.bubsie.mobile

import android.app.AlarmManager
import android.app.KeyguardManager
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.appwidget.AppWidgetProviderInfo.WIDGET_CATEGORY_HOME_SCREEN
import android.content.BroadcastReceiver
import android.content.ComponentCallbacks
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.SizeF
import android.view.View
import android.widget.RemoteViews
import androidx.core.content.edit
import org.json.JSONObject
import java.util.TimeZone
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt

internal fun Context.store() = getSharedPreferences("care-widget", Context.MODE_PRIVATE)
internal fun Context.locked() = getSystemService(KeyguardManager::class.java).isKeyguardLocked

internal fun Context.zoneAndInstall() = "${TimeZone.getDefault().id} ${packageManager.getPackageInfo(packageName, 0).lastUpdateTime}"

internal class Look(val now: Palette, val night: Palette?) {
    companion object {
        fun of(context: Context, view: WidgetView, style: Style): Look {
            fun palette(dark: Boolean) = if (style.colors && Build.VERSION.SDK_INT >= 31) Palette.system(context, dark)
            else if (dark) WidgetCore.design.dark else WidgetCore.design.light
            if (Build.VERSION.SDK_INT >= 31) {
                val night = palette(view.darkWhenDark).takeIf { view.darkWhenDark != view.darkWhenLight }
                return Look(palette(view.darkWhenLight), night)
            }
            val mode = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
            val dark = mode == Configuration.UI_MODE_NIGHT_YES
            return Look(palette(if (dark) view.darkWhenDark else view.darkWhenLight), null)
        }
    }
}

internal data class Style(
    val backdrop: Boolean = false, val name: Boolean = false, val colors: Boolean = false, val shape: String? = null,
    val hidden: Set<String> = emptySet(),
) {
    fun stats(view: WidgetView) = view.stats.filter { Item(it.kind, Part.STAT).key !in hidden }
}

internal class Frame(
    val context: Context, widget: HomeWidget, val view: WidgetView, val look: Look, size: SizeF, val style: Style,
    val hidden: Boolean, val tap: PendingIntent, val copies: Int,
) {
    val stats = style.stats(view)
    val shape = ThemeShape.find(style.shape)
    val baby = view.baby.takeIf { style.name && size.height >= StatsLayout.NAME + CareLayout.SHORTEST_BUTTON }
    val top = if (baby == null) 0f else StatsLayout.NAME

    val padding = if (style.backdrop) widget.padding(context, view, SizeF(size.width, size.height - top), style) else 0f
    val width = size.width - 2 * padding
    val height = size.height - 2 * padding

    /** Pixels per dp that keep every copy of the drawings inside the system's limit for one update. */
    fun painter(pages: Int = 1, drawn: Float = min(height, 400f)): WidgetPainter {
        val metrics = context.resources.displayMetrics
        val limit = 1.5f * 4 * metrics.widthPixels * metrics.heightPixels
        val bytes = 4 * width * drawn * pages * copies * if (look.night == null) 1 else 2
        return WidgetPainter(context, WidgetCore.design, min(metrics.density, sqrt(limit * .7f / bytes)))
    }

    fun place(views: RemoteViews, id: Int, box: Box) {
        fun px(dp: Float) = ((dp + padding) * context.resources.displayMetrics.density).roundToInt().coerceAtLeast(0)
        views.setViewPadding(id, px(box.left), px(box.top), px(width - box.right), px(height - box.bottom))
    }

    /**
     * Cells that share [box] equally. The launcher divides the space it really has,
     * so gaps and edges stay exact when that is less than it reported.
     */
    fun group(row: Boolean, box: Box, cells: List<RemoteViews>, gap: Float = StatsLayout.GAP): RemoteViews {
        val layout = when {
            !row -> R.layout.widget_column
            gap < StatsLayout.GAP -> R.layout.widget_row_close
            else -> R.layout.widget_row
        }
        val group = RemoteViews(context.packageName, layout)
        place(group, R.id.group, box)
        cells.forEach { group.addView(R.id.group, it) }
        return group
    }

    fun image(views: RemoteViews, id: Int, draw: (Palette) -> Bitmap) {
        val now = draw(look.now)
        if (look.night != null && Build.VERSION.SDK_INT >= 31) {
            views.setIcon(id, "setImageIcon", Icon.createWithBitmap(now), Icon.createWithBitmap(draw(look.night)))
        } else {
            views.setImageViewBitmap(id, now)
        }
    }

    fun tint(views: RemoteViews, id: Int, pick: (Palette) -> Int) = color(views, id, "setColorFilter", pick)

    fun color(views: RemoteViews, id: Int, method: String, pick: (Palette) -> Int) {
        if (look.night != null && Build.VERSION.SDK_INT >= 31) {
            views.setColorInt(id, method, pick(look.now), pick(look.night))
        } else {
            views.setInt(id, method, pick(look.now))
        }
    }

    fun begin(views: RemoteViews, painter: WidgetPainter) {
        views.setOnClickPendingIntent(android.R.id.background, tap)
        views.setViewVisibility(R.id.backdrop, if (style.backdrop) View.VISIBLE else View.GONE)
        tint(views, R.id.backdrop) { it.surface }
        views.setViewVisibility(R.id.baby_name, if (baby == null) View.GONE else View.VISIBLE)
        views.setContentDescription(R.id.baby_name, baby.orEmpty())
        place(views, R.id.baby_name, Box(0f, 0f, width, height))
        if (baby == null) views.setImageViewBitmap(R.id.baby_name, null)
        else image(views, R.id.baby_name) { painter.name(baby, width, it) }
    }
}

internal abstract class HomeWidget : AppWidgetProvider() {
    abstract val title: Int
    abstract val usual: SizeF
    open val smallest = SizeF(130f, 96f)
    abstract fun build(frame: Frame, id: Int): RemoteViews
    abstract fun padding(context: Context, view: WidgetView, space: SizeF, style: Style): Float
    protected val paddings = generateSequence(StatsLayout.GAP) { it - .5f }.takeWhile { it >= 0 }

    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = HomeWidgets.redraw(context)

    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) =
        HomeWidgets.redraw(context)

    override fun onDeleted(context: Context, ids: IntArray) {
        HomeWidgets.forget(context, ids)
        HomeWidgets.refresh(context)
    }

    override fun onRestored(context: Context, oldIds: IntArray, newIds: IntArray) =
        HomeWidgets.restore(context, oldIds, newIds)
}

internal object HomeWidgets {
    const val REFRESH = "app.bubsie.mobile.REFRESH_HOME_WIDGETS"
    private const val TICK = 5 * 60_000L
    private const val STALE = 25 * 60_000L
    private const val ASK_AGAIN = 60_000L
    private const val UNLOCK = 10_000L
    private val KEPT = listOf("backdrop", "name", "page", "colors", "shape", "off")
    private val widgets = listOf(CareWidget(), DayStatsWidget(), TimerStarterWidget())
    private val main = Handler(Looper.getMainLooper())
    val drawing: ExecutorService = Executors.newSingleThreadExecutor()
    private var expire: Runnable? = null
    private var hidden = emptySet<Int>()
    private var listening = false
    var clock: () -> Long = System::currentTimeMillis

    fun store(context: Context) = context.getSharedPreferences("home-widgets", Context.MODE_PRIVATE)

    fun style(context: Context, id: Int, view: WidgetView) = store(context).run {
        Style(
            getBoolean("backdrop-$id", false), getBoolean("name-$id", view.several), getBoolean("colors-$id", false),
            getString("shape-$id", null), getString("off-$id", null)?.split(' ')?.toSet().orEmpty(),
        )
    }

    fun setStyle(context: Context, id: Int, view: WidgetView, style: Style) = store(context).edit {
        putBoolean("backdrop-$id", style.backdrop)
        putBoolean("colors-$id", style.colors)
        // A null removes the key.
        putString("shape-$id", style.shape)
        putString("off-$id", style.hidden.sorted().joinToString(" ").ifEmpty { null })
        if (style.name != style(context, id, view).name) {
            if (style.name == view.several) remove("name-$id") else putBoolean("name-$id", style.name)
        }
    }

    fun page(context: Context, id: Int) = store(context).getInt("page-$id", 0)
    fun setPage(context: Context, id: Int, page: Int) = store(context).edit { putInt("page-$id", page) }

    fun forget(context: Context, ids: IntArray) = store(context).edit {
        for (id in ids) for (key in KEPT) remove("$key-$id")
    }

    fun restore(context: Context, oldIds: IntArray, newIds: IntArray) {
        // Read everything first. An old id can be another widget's new one.
        val saved = store(context).all
        forget(context, oldIds + newIds)
        store(context).edit {
            for ((old, new) in oldIds.zip(newIds)) for (key in KEPT) when (val value = saved["$key-$old"]) {
                is Boolean -> putBoolean("$key-$new", value)
                is Int -> putInt("$key-$new", value)
                is String -> putString("$key-$new", value)
            }
        }
        redraw(context)
    }

    private fun ids(context: Context, widget: HomeWidget): IntArray =
        AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context, widget.javaClass))

    fun owner(context: Context, id: Int): HomeWidget? {
        val provider = AppWidgetManager.getInstance(context).getAppWidgetInfo(id)?.provider
        return widgets.find { provider == ComponentName(context, it.javaClass) }
    }

    fun view(context: Context, hidden: Boolean): WidgetView {
        val saved = context.store()
        val facts = JSONObject(saved.getString("snapshot", null) ?: "{}").optJSONObject("home")?.toString()
        val now = clock()
        val observed = saved.getLong("observed", 0)
        val seen = if (WidgetPolicy.showTimer(1, observed, now)) now else min(observed, now - 1)
        return WidgetCore.view(facts, now, seen, hidden)
    }

    private val saving = Any()

    fun save(context: Context, snapshot: String): Unit = synchronized(saving) {
        val saved = context.store()
        val value = snapshot.takeIf { it.startsWith("{") } ?: "{}"
        val now = clock()
        val savedThisMinute = saved.getLong("observed", 0) / 60_000 == now / 60_000
        if (savedThisMinute && saved.getString("snapshot", null) == value) return
        saved.edit {
            putString("snapshot", value)
            putString("saved-under", context.zoneAndInstall())
            putLong("observed", now)
        }
        refreshSoon(context)
    }

    private fun observe(context: Context) {
        if (listening) return
        val app = context.applicationContext
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = refresh(context, intent.action == Intent.ACTION_SCREEN_OFF)
        }
        app.registerReceiver(receiver, IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_USER_PRESENT)
            addAction(Intent.ACTION_SCREEN_ON)
        })
        // A new wallpaper changes the system's colors, which arrive as a new configuration.
        app.registerComponentCallbacks(object : ComponentCallbacks {
            override fun onConfigurationChanged(configuration: Configuration) = refreshSoon(app)
            @Deprecated("Deprecated in Java")
            override fun onLowMemory() = Unit
        })
        listening = true
    }

    fun refreshSoon(context: Context) {
        val app = context.applicationContext
        drawing.execute { refresh(app) }
    }

    @Synchronized
    fun redraw(context: Context) {
        hidden = emptySet()
        refresh(context)
    }

    @Synchronized
    fun refresh(context: Context, hide: Boolean = false) {
        val placed = widgets.associateWith { ids(context, it) }.filterValues { it.isNotEmpty() }
        if (placed.isEmpty()) return schedule(context, null, placed.keys, false)
        observe(context)
        TimerStarterWidget.settle(context)
        val locked = hide || context.locked()
        val manager = AppWidgetManager.getInstance(context)
        for ((widget, ids) in placed) for (id in ids) if (!locked || id !in hidden) {
            manager.updateAppWidget(id, draw(context, widget, id, manager.getAppWidgetOptions(id), locked))
        }
        hidden = if (locked) placed.values.flatMap { it.asList() }.toSet() else emptySet()
        val view = view(context, locked)
        if (!locked) askForUpdate(context, view)
        schedule(context, view, placed.keys, locked)
    }

    fun preview(context: Context, widget: HomeWidget, id: Int, size: SizeF, style: Style): RemoteViews {
        val view = view(context, context.locked())
        return widget.build(frame(context, widget, view, size, style, context.locked(), WIDGET_CATEGORY_HOME_SCREEN, 1), id)
    }

    /** Launchers can lay out fewer pixels than they report. The Pixel launcher's rows are 5% shorter. */
    fun tight(size: SizeF) = SizeF(size.width, size.height * .95f)

    private fun draw(context: Context, widget: HomeWidget, id: Int, options: Bundle, locked: Boolean): RemoteViews {
        val category = options.getInt(AppWidgetManager.OPTION_APPWIDGET_HOST_CATEGORY)
        val view = view(context, !WidgetPolicy.showDetails(category, locked))
        val sizes = sizes(options).ifEmpty { listOf(widget.usual) }
        val style = style(context, id, view)
        fun build(size: SizeF, copies: Int) = widget.build(frame(context, widget, view, size, style, locked, category, copies), id)
        // Android 12 picks by the view's real size, not the reported one.
        if (Build.VERSION.SDK_INT >= 31) {
            val copies = sizes.size + 2
            return RemoteViews(buildMap {
                // The Pixel launcher can shrink widgets to fit a new grid without saying so.
                put(SizeF(40f, 40f), build(widget.smallest, copies))
                for (size in sizes) put(SizeF(size.width * .9f, size.height * .9f), build(tight(size), copies))
                put(sizes[0], build(sizes[0], copies))
            })
        }
        val drawn = sizes.map { build(tight(it), sizes.size) }
        return if (drawn.size == 1) drawn[0] else RemoteViews(drawn[1], drawn[0])
    }

    fun frame(
        context: Context, widget: HomeWidget, view: WidgetView, size: SizeF, style: Style, locked: Boolean, category: Int, copies: Int,
    ): Frame {
        val hidden = !WidgetPolicy.showDetails(category, locked)
        val recover = locked && category == WIDGET_CATEGORY_HOME_SCREEN && context.store().getString("snapshot", "{}") != "{}"
        val tap = if (recover) {
            val refresh = Intent(context, WidgetClock::class.java).setAction(REFRESH)
            PendingIntent.getBroadcast(context, 0, refresh, PendingIntent.FLAG_IMMUTABLE)
        } else {
            open(context)
        }
        return Frame(context, widget, view, Look.of(context, view, style), size, style, hidden, tap, copies)
    }

    fun open(context: Context): PendingIntent = PendingIntent.getActivity(
        context, 0, Intent(context, BubsieActivity::class.java), PendingIntent.FLAG_IMMUTABLE
    )

    private fun sizes(options: Bundle): List<SizeF> {
        if (Build.VERSION.SDK_INT >= 31) {
            @Suppress("DEPRECATION")
            val exact = options.getParcelableArrayList<SizeF>(AppWidgetManager.OPTION_APPWIDGET_SIZES)
            if (!exact.isNullOrEmpty()) return exact.distinctBy { (it.width / 4).toInt() to (it.height / 4).toInt() }
        }
        fun size(width: String, height: String) = SizeF(options.getInt(width).toFloat(), options.getInt(height).toFloat())
        return listOf(
            size(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT),
            size(AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH, AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT),
        ).filter { it.width > 0 && it.height > 0 }.distinct()
    }

    private fun outdated(context: Context, view: WidgetView) =
        !view.current || context.store().getString("saved-under", null) != context.zoneAndInstall()

    private fun askForUpdate(context: Context, view: WidgetView) {
        val saved = context.store()
        if (saved.getString("snapshot", "{}") == "{}") return
        val now = clock()
        val old = now - saved.getLong("observed", 0) !in 0 until STALE
        val asked = now - store(context).getLong("asked", 0) in 0 until ASK_AGAIN
        if (view.scope != null && !outdated(context, view) && !old || asked) return
        store(context).edit { putLong("asked", now) }
        Controls.dispatch(context, "refresh")
    }

    private fun schedule(context: Context, view: WidgetView?, placed: Set<HomeWidget>, locked: Boolean) {
        val alarms = context.getSystemService(AlarmManager::class.java)
        val refresh = Intent(context, WidgetClock::class.java).setAction(REFRESH)
        val alarm = PendingIntent.getBroadcast(context, 1, refresh, PendingIntent.FLAG_IMMUTABLE)
        expire?.let(main::removeCallbacks)
        if (view == null) return alarms.cancel(alarm)
        val now = clock()
        val tap = TimerStarterWidget.next(context, now)
        if (tap != null) {
            // The alarm below covers a process that Android has frozen meanwhile.
            expire = Runnable { refresh(context) }.also { main.postDelayed(it, (tap - now).coerceAtLeast(0) + 50) }
        }
        val next = listOfNotNull(
            WidgetPolicy.approach(view.next, now), tap?.let { WidgetPolicy.approach(it, now) },
            (now + TICK).takeIf { placed.any { it !is TimerStarterWidget } },
            (now + ASK_AGAIN).takeIf { view.scope != null && outdated(context, view) },
            // Alarms that do not wake the device are delivered as it wakes, just before an unlock.
            (now + UNLOCK).takeIf { locked },
        ).min()
        alarms.set(AlarmManager.RTC, next, alarm)
    }
}

class WidgetClock : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        HomeWidgets.refresh(context)
        if (!context.locked() || !context.getSystemService(PowerManager::class.java).isInteractive) return
        // Android holds back the unlock broadcast from a process it has frozen, and from
        // this one until this receiver finishes. So stay a moment and watch for the unlock.
        val waiting = goAsync()
        val main = Handler(Looper.getMainLooper())
        val until = SystemClock.elapsedRealtime() + WATCH
        main.post(object : Runnable {
            override fun run() {
                val locked = context.locked()
                if (locked && SystemClock.elapsedRealtime() < until) {
                    main.postDelayed(this, 250)
                    return
                }
                if (!locked) HomeWidgets.refresh(context)
                waiting.finish()
            }
        })
    }

    private companion object {
        /** Less than the ten seconds Android allows a receiver. */
        const val WATCH = 8_000L
    }
}
