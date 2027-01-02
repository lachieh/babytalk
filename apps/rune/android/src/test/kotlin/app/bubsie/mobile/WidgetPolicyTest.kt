package app.bubsie.mobile

import android.appwidget.AppWidgetProviderInfo
import org.junit.Assert.*
import org.junit.Test

class WidgetPolicyTest {
    @Test fun onlyUnlockedHomeCanShowDetails() {
        val home = AppWidgetProviderInfo.WIDGET_CATEGORY_HOME_SCREEN
        assertTrue(WidgetPolicy.showDetails(home, false))
        assertFalse(WidgetPolicy.showDetails(home, true))
        assertFalse(WidgetPolicy.showDetails(AppWidgetProviderInfo.WIDGET_CATEGORY_KEYGUARD, false))
        assertFalse(WidgetPolicy.showDetails(0, false))
    }

    @Test fun staleOrFutureTimersAreHidden() {
        assertTrue(WidgetPolicy.showTimer(1, 100, 101))
        assertFalse(WidgetPolicy.showTimer(1, 100, 1_800_100))
        assertFalse(WidgetPolicy.showTimer(1, 100, 99))
        assertFalse(WidgetPolicy.showTimer(102, 100, 101))
    }

    @Test fun alarmsReachMidnightPromptlyHoweverLateAndroidDeliversThem() {
        for (lateness in listOf(0.0, 0.4, 0.75)) for (delay in listOf(3_000L, 40_000L, 300_000L, 14_400_000L)) {
            var now = 0L
            var alarms = 0
            while (now < delay) {
                val at = WidgetPolicy.approach(delay, now)
                val slack = if (at - now <= 10_000) 0.0 else (at - now) * lateness
                // Android also rounds very short alarms up to five seconds.
                now += maxOf(5_000L, at - now) + slack.toLong()
                alarms++
            }
            assertTrue("$delay at $lateness: $now", now - delay <= 5_000)
            assertTrue(alarms < 20)
        }
    }
}
