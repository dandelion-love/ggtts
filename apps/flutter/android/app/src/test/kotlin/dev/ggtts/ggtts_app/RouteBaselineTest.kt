package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class RouteBaselineTest {
    @Test fun adaptiveAccountingAllowsSameObservedRouteOnly() {
        val route = RouteBaseline()
        assertArrayEquals(longArrayOf(0, 1, 0), route.adaptiveObservation())
        assertTrue(route.initialEvent(7))
        assertArrayEquals(longArrayOf(1, 1, 1), route.adaptiveObservation())
        assertFalse(route.initialEvent(7))
        assertFalse(route.trackingValid())
        assertArrayEquals(longArrayOf(2, 1, 1), route.adaptiveObservation())
        assertFalse(route.initialEvent(8))
        assertArrayEquals(longArrayOf(3, 0, 1), route.adaptiveObservation())
        assertFalse(route.initialEvent(7))
        assertArrayEquals(longArrayOf(4, 0, 1), route.adaptiveObservation())
        val nullRoute = RouteBaseline()
        assertFalse(nullRoute.initialEvent(null))
        assertArrayEquals(longArrayOf(1, 0, 0), nullRoute.adaptiveObservation())
        assertTrue(nullRoute.initialEvent(7))
        assertArrayEquals(longArrayOf(2, 0, 1), nullRoute.adaptiveObservation())
    }

    @Test fun adaptiveEventRevisionSaturationFailsClosed() {
        val route = RouteBaseline()
        assertTrue(route.initialEvent(7))
        val field = RouteBaseline::class.java.getDeclaredField("adaptiveEventRevision")
        field.isAccessible = true
        field.setLong(route, Long.MAX_VALUE - 1)
        assertFalse(route.initialEvent(7))
        assertEquals(Long.MAX_VALUE, route.adaptiveObservation()[0])
        assertFalse(route.initialEvent(7))
        assertEquals(0L, route.adaptiveObservation()[1])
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
