package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class RouteBaselineTest {
    @Test fun diagnosticClassifiesRouteEventsWithoutChangingInvalidation() {
        val initialNull = RouteBaseline()
        assertFalse(initialNull.initialEvent(null))
        assertArrayEquals(longArrayOf(1, 1), initialNull.diagnostic())
        assertFalse(initialNull.trackingValid())
        for ((next, category) in listOf(7 to 3L, 8 to 4L, null to 5L)) {
            val route = RouteBaseline()
            assertTrue(route.initialEvent(7))
            assertArrayEquals(longArrayOf(2, 1), route.diagnostic())
            assertFalse(route.initialEvent(next))
            assertArrayEquals(longArrayOf(category, 2), route.diagnostic())
            assertFalse(route.trackingValid())
        }
    }

    @Test fun baselineBeforeWriteIsAllowedButLaterEventsFailClosed() {
        val route = RouteBaseline()
        assertFalse(route.beginWrite())
        assertTrue(route.initialEvent(2))
        assertEquals(2, route.routeId())
        assertTrue(route.beginWrite())
        assertFalse(route.initialEvent(2))
        assertFalse(route.trackingValid())
    }

    @Test fun writesWaitForInitialCallbackAndLaterEventsFailClosed() {
        val route = RouteBaseline()
        assertFalse(route.beginWrite())
        assertTrue(route.initialEvent(7))
        assertTrue(route.beginWrite())
        assertFalse(route.initialEvent(7))
        assertFalse(RouteBaseline().initialEvent(null))
        val duplicate = RouteBaseline()
        assertTrue(duplicate.initialEvent(7))
        assertFalse(duplicate.initialEvent(7))
    }

    @Test fun eventAfterWriteBeginsCannotBeClassifiedAsInitial() {
        val route = RouteBaseline()
        val began = CountDownLatch(1)
        val done = CountDownLatch(1)
        val accepted = AtomicBoolean(true)
        val worker = Thread {
            check(began.await(2, TimeUnit.SECONDS))
            accepted.set(route.initialEvent(4))
            done.countDown()
        }
        worker.start()
        assertTrue(route.initialEvent(3))
        assertTrue(route.beginWrite())
        began.countDown()
        assertTrue(done.await(2, TimeUnit.SECONDS))
        worker.join(2000)
        assertFalse(worker.isAlive)
        assertFalse(accepted.get())
    }
}
