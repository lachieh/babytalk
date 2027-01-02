package app.bubsie.mobile

import android.R.color.*
import android.content.Context
import android.graphics.Color
import androidx.annotation.RequiresApi
import org.json.JSONArray
import org.json.JSONObject

internal interface Core {
    fun tokens(): String
    fun present(facts: String?, now: Long, seen: Long, hidden: Boolean): String
}

private object RustCore : Core {
    init {
        System.loadLibrary("bubsie")
    }

    external override fun tokens(): String
    external override fun present(facts: String?, now: Long, seen: Long, hidden: Boolean): String
}

internal object WidgetCore {
    var core: Core? = null
    private val used get() = core ?: RustCore

    val design by lazy { Design(JSONObject(used.tokens())) }

    fun view(facts: String?, now: Long, seen: Long, hidden: Boolean) =
        WidgetView(JSONObject(used.present(facts, now, seen, hidden)), fresh = seen == now)
}

internal class Design(json: JSONObject) {
    val light = Palette(json.getJSONObject("light"))
    val dark = Palette(json.getJSONObject("dark"))
    val shapes = json.getJSONArray("shapes").map { i ->
        getJSONArray(i).map { getDouble(it).toFloat() }.toFloatArray()
    }
    private val icons = json.getJSONObject("icons")
    fun icon(name: String): String = icons.getString(name)
}

internal class Palette(val onPrimary: Int = Color.WHITE, private val color: (String) -> Int) {
    constructor(json: JSONObject) : this(color = json::getInt)

    operator fun get(name: String) = color(name)
    fun fill(kind: String) = this["$kind-100"]
    fun ink(kind: String) = this["$kind-500"]
    val surface get() = this["surface"]
    val raised get() = this["surface-raised"]
    val line get() = this["neutral-200"]
    val border get() = this["neutral-300"]
    val weak get() = this["neutral-400"]
    val muted get() = this["neutral-600"]
    val ink get() = this["neutral-700"]
    val text get() = this["neutral-800"]
    val primary get() = this["primary-500"]

    companion object {
        @RequiresApi(31)
        fun system(context: Context, dark: Boolean): Palette {
            fun pick(light: Int, night: Int) = context.getColor(if (dark) night else light)
            return Palette(pick(system_accent1_0, system_accent1_800)) { name ->
                when (name) {
                    "feed-100" -> pick(system_accent1_100, system_accent1_700)
                    "feed-500" -> pick(system_accent1_600, system_accent1_200)
                    "sleep-100" -> pick(system_accent2_100, system_accent2_700)
                    "sleep-500" -> pick(system_accent2_600, system_accent2_200)
                    "diaper-100" -> pick(system_accent3_100, system_accent3_700)
                    "diaper-500" -> pick(system_accent3_600, system_accent3_200)
                    "surface" -> pick(system_neutral1_50, system_neutral1_900)
                    "surface-raised" -> pick(system_neutral1_10, system_neutral1_800)
                    "neutral-200" -> pick(system_neutral2_200, system_neutral2_700)
                    "neutral-300" -> pick(system_neutral2_300, system_neutral2_600)
                    "neutral-400" -> pick(system_neutral2_500, system_neutral2_400)
                    "neutral-600" -> pick(system_neutral2_700, system_neutral2_200)
                    "neutral-700" -> pick(system_neutral2_700, system_neutral2_100)
                    "neutral-800" -> pick(system_neutral1_900, system_neutral1_50)
                    "primary-500" -> pick(system_accent1_600, system_accent1_200)
                    else -> error("No system color for $name")
                }
            }
        }
    }
}

internal class Stat(json: JSONObject) {
    val kind: String = json.getString("kind")
    val shape = json.getInt("shape")
    val spoken: String = json.getString("spoken")
    val text = StatText(
        json.getString("value"), json.getString("title"),
        json.string("since"), json.string("detail"), json.getBoolean("running"),
    )
}

internal class WidgetView(json: JSONObject, val fresh: Boolean) {
    val scope = json.string("scope")
    val baby = json.string("baby")
    val several = json.getBoolean("several")
    val current = json.getBoolean("current")
    val darkWhenLight = json.getJSONArray("dark").getBoolean(0)
    val darkWhenDark = json.getJSONArray("dark").getBoolean(1)
    val next = json.getLong("next")
    val stats = json.getJSONArray("stats").map { Stat(getJSONObject(it)) }
    val actions = json.getJSONArray("actions").map { action(getJSONObject(it)) }

    private fun action(json: JSONObject) = Action(
        json.getString("kind"), json.getString("name"), json.getString("variant"),
        json.getString("running"), json.getBoolean("instant"),
        json.string("start"), json.string("undo"),
        json.optJSONObject("timer")?.let {
            val paused = if (it.isNull("elapsed_seconds")) null else it.getLong("elapsed_seconds")
            Timer(it.getString("id"), it.getLong("started"), paused, it.getString("finish"))
        },
    )
}

internal fun JSONObject.string(name: String): String? = if (isNull(name)) null else getString(name)
private fun <T> JSONArray.map(read: JSONArray.(Int) -> T): List<T> = List(length()) { read(it) }
