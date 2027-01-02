package app.bubsie.mobile

import android.appwidget.AppWidgetProviderInfo
import java.util.concurrent.TimeUnit

internal object WidgetPolicy {
    fun showDetails(category: Int, locked: Boolean): Boolean =
        !locked && category == AppWidgetProviderInfo.WIDGET_CATEGORY_HOME_SCREEN

    // The provider is periodically redrawn even when the Rune host is suspended.
    fun showTimer(started: Long, observed: Long, now: Long): Boolean =
        started in 1..now && observed in (now - TimeUnit.MINUTES.toMillis(30) + 1)..now

    /**
     * Android may deliver an alarm late by three quarters of its delay, but not at all late
     * within ten seconds. So stop short, and set the next one from there.
     */
    fun approach(time: Long, now: Long): Long =
        if (time - now <= 10_000) time else now + (time - now) * 55 / 100
}
