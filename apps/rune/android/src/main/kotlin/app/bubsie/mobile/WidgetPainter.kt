package app.bubsie.mobile

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.text.TextPaint
import android.text.TextUtils
import androidx.core.graphics.PathParser
import androidx.core.graphics.createBitmap
import androidx.core.graphics.withTranslation
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** RemoteViews cannot use the app's fonts, icons or blobs, so they are drawn here. */
internal class WidgetPainter(context: Context, private val design: Design, private val scale: Float) : Measure {
    private val density = context.resources.displayMetrics.densityDpi
    private val screen = context.resources.displayMetrics.density
    private val paint = TextPaint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply { isLinearText = true }
    private val fonts = Type.entries.associateWith { typeface(context, it) }

    private fun text(type: Type, size: Float) = paint.apply {
        typeface = fonts[type]
        letterSpacing = type.tracking
        textSize = size
        style = Paint.Style.FILL
    }

    override fun width(text: String, type: Type, size: Float): Float {
        // Measure large, because Android rounds advances at small sizes.
        return text(type, 100f).measureText(text) * size / 100
    }

    private fun draw(
        width: Float, height: Float, config: Bitmap.Config = Bitmap.Config.ARGB_8888, paint: Canvas.() -> Unit,
    ): Bitmap {
        val bitmap = createBitmap(max(1, ceil(width * scale).toInt()), max(1, ceil(height * scale).toInt()), config)
        bitmap.density = (density * scale / screen).roundToInt()
        Canvas(bitmap).apply { scale(scale, scale); paint() }
        return bitmap
    }

    private fun Canvas.line(text: String, type: Type, size: Float, height: Float, left: Float, top: Float, color: Int) {
        val brush = text(type, size)
        brush.color = color
        val metrics = brush.fontMetrics
        drawText(text, left, top + (height - metrics.descent - metrics.ascent) / 2, brush)
    }

    private fun ellipsize(text: String, type: Type, size: Float, width: Float) =
        TextUtils.ellipsize(text, text(type, size), max(0f, width), TextUtils.TruncateAt.END).toString()

    private fun Canvas.icon(name: String, size: Float, left: Float, top: Float, color: Int, weight: Float = 1.75f) =
        withTranslation(left, top) {
            scale(size / 24, size / 24)
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = weight
            paint.strokeCap = Paint.Cap.ROUND
            paint.strokeJoin = Paint.Join.ROUND
            paint.color = color
            drawPath(PathParser.createPathFromPathData(design.icon(name)), paint)
        }

    private fun Canvas.pill(left: Float, top: Float, width: Float, height: Float, color: Int) {
        paint.style = Paint.Style.FILL
        paint.color = color
        val radius = min(width, height) / 2
        drawRoundRect(left, top, left + width, top + height, radius, radius, paint)
    }

    private fun nameWidth(baby: String, width: Float) = width(shortened(baby, width), Type.STRONG, 12f) + 18

    private fun shortened(baby: String, width: Float) = ellipsize(baby, Type.STRONG, 12f, width - 18)

    fun name(baby: String, width: Float, colors: Palette): Bitmap {
        val text = shortened(baby, width)
        val pill = nameWidth(baby, width)
        return draw(pill, 18f) {
            pill(0f, 0f, pill, 18f, colors.raised)
            line(text, Type.STRONG, 12f, 18f, 9f, 0f, colors.ink)
        }
    }

    fun blob(shape: FloatArray, width: Float, height: Float) = draw(width, height, Bitmap.Config.ALPHA_8) {
        paint.style = Paint.Style.FILL
        paint.color = android.graphics.Color.BLACK
        drawPath(blobPath(shape, width, height), paint)
    }

    fun blob(shape: ThemeShape, width: Float, height: Float) = draw(width, height, Bitmap.Config.ALPHA_8) {
        paint.style = Paint.Style.FILL
        paint.color = android.graphics.Color.BLACK
        drawPath(Path(shape.path).apply { transform(Matrix().apply { setScale(width, height) }) }, paint)
    }

    fun iconAndValue(kind: String, value: String, width: Float, height: Float, colors: Palette): Bitmap {
        val size = min(20f, min(height * .32f, width * .76f / width(value, Type.VALUE, 1f)))
        val icon = min(18f, height * .3f)
        return stack(kind, icon, value, Type.VALUE, size, null, false, 1f, colors.ink(kind), colors.text, 1.75f)
    }

    fun words(lines: List<StatsLayout.Line>, colors: Palette, ink: Int): Bitmap {
        val width = lines.maxOf { it.width } + 2
        val height = lines.sumOf { (it.height + it.margin).toDouble() }.toFloat()
        return draw(width, height) {
            var y = 0f
            for (line in lines) {
                y += line.margin
                var x = (width - line.width) / 2
                if (line.dot) {
                    pill(x, y + (line.height - StatsLayout.DOT) / 2, StatsLayout.DOT, StatsLayout.DOT, ink)
                    x += StatsLayout.DOT + StatsLayout.DOT_GAP
                }
                val color = when (line.role) {
                    StatsLayout.Role.VALUE -> colors.text
                    StatsLayout.Role.SINCE -> colors.ink
                    else -> colors.muted
                }
                line(line.text, line.type, line.size, line.height, x, y, color)
                y += line.height
            }
        }
    }

    fun locked(name: String, type: Type, size: Float, room: Float, flat: Boolean, color: Int, textColor: Int): Bitmap {
        val fitted = min(size, room / width(name, type, 1f))
        return stack("lock", 18f, name, type, fitted, null, flat, if (flat) 9f else 5f, color, textColor, 2f)
    }

    fun dots(stats: List<Stat>, shown: IntRange, colors: Palette): Bitmap {
        val sizes = stats.indices.map { if (it in shown) 12f else 5f }
        val height = 10 + sizes.sum() + 4 * (sizes.size - 1)
        return draw(StatsLayout.PILL, height) {
            pill(0f, 0f, StatsLayout.PILL, height, colors.raised)
            var y = 5f
            sizes.forEachIndexed { i, size ->
                pill(3.5f, y, 5f, size, if (i in shown) colors.ink(stats[i].kind) else colors.border)
                y += size + 4
            }
        }
    }

    fun ready(action: Action, plan: TimerLayout.Plan, colors: Palette): Bitmap {
        val variant = if (plan.full) ellipsize(action.variant, Type.BODY, 12f, plan.width - 12) else null
        val gap = if (plan.flat) 9f else if (plan.tiny) 3f else 6f
        val size = min(plan.nameSize, (plan.width - 8) / width(action.name, Type.STRONG, 1f))
        return stack(
            action.kind, min(plan.iconSize, plan.width - 12), action.name, Type.STRONG, size, variant, plan.flat, gap,
            colors.ink(action.kind), colors.text, 1.75f, colors.ink,
        )
    }

    private fun stack(
        icon: String, iconSize: Float, name: String, type: Type, size: Float, note: String?, flat: Boolean,
        gap: Float, color: Int, textColor: Int, weight: Float, noteColor: Int = textColor,
    ): Bitmap {
        val named = width(name, type, size)
        val line = size * 1.25f
        if (flat) {
            val height = max(iconSize, line)
            return draw(iconSize + gap + named + 1, height) {
                icon(icon, iconSize, 0f, (height - iconSize) / 2, color, weight)
                line(name, type, size, height, iconSize + gap, 0f, textColor)
            }
        }
        val noted = if (note == null) 0f else width(note, Type.BODY, 12f)
        val width = max(iconSize, max(named, noted)) + 1
        return draw(width, iconSize + gap + line + if (note == null) 0 else 3 + 15) {
            icon(icon, iconSize, (width - iconSize) / 2, 0f, color, weight)
            line(name, type, size, line, (width - named) / 2, iconSize + gap, textColor)
            if (note != null) line(note, Type.BODY, 12f, 15f, (width - noted) / 2, iconSize + gap + line + 3, noteColor)
        }
    }

    fun state(kind: String, texts: List<String>, plan: TimerLayout.Plan, colors: Palette): Bitmap {
        val icon = if (plan.flat) 0f else if (plan.named) 15f else 16f
        val gap = if (plan.flat || !plan.named) 0f else 4f
        val room = plan.stateRoom - icon - gap - 2
        val text = texts.find { width(it, Type.STRONG, 12f) <= room } ?: texts.last()
        val size = (12 * room / width(text, Type.STRONG, 12f)).takeIf { it in 10.8f..12f } ?: 12f
        val shown = if (plan.flat || plan.named) ellipsize(text, Type.STRONG, size, room) else ""
        return draw(icon + gap + width(shown, Type.STRONG, size) + 1, max(15f, icon)) {
            if (icon > 0) icon(kind, icon, 0f, 0f, colors.ink(kind))
            line(shown, Type.STRONG, size, max(15f, icon), icon + gap, 0f, colors.ink)
        }
    }

    fun icon(name: String, size: Float, color: Int, weight: Float = 1.75f) =
        draw(size, size) { icon(name, size, 0f, 0f, color, weight) }

    fun label(text: String, size: Float, color: Int): Bitmap {
        val lines = text.lines()
        val widths = lines.map { width(it, Type.STRONG, size) }
        val height = size * 1.25f
        return draw(widths.max() + 1, height * lines.size) {
            lines.forEachIndexed { i, line -> line(line, Type.STRONG, size, height, (widths.max() - widths[i]) / 2, i * height, color) }
        }
    }

    companion object {
        private val typefaces = mutableMapOf<Type, Typeface>()

        @Synchronized
        fun typeface(context: Context, type: Type) = typefaces.getOrPut(type) {
            if (type.serif) Typeface.createFromAsset(context.assets, "fonts/InstrumentSerif-Regular.ttf")
            else Typeface.Builder(context.assets, "fonts/PlusJakartaSans.ttf")
                .setFontVariationSettings("'wght' ${type.weight}").build()!!
        }
    }
}

internal fun blobPath(shape: FloatArray, width: Float, height: Float) = Path().apply {
    // Path takes x and y for each corner. CSS lists every x, then every y.
    val radii = FloatArray(8) { if (it % 2 == 0) shape[it / 2] * width else shape[4 + it / 2] * height }
    addRoundRect(0f, 0f, width, height, radii, Path.Direction.CW)
}
