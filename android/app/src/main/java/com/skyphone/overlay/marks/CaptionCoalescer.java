package com.skyphone.overlay.marks;

import java.util.function.BiConsumer;
import java.util.function.Consumer;
import java.util.function.LongSupplier;

/** Coalesces streaming caption deltas into ~15 Hz updates; turn endings and clears flush immediately. */
final class CaptionCoalescer {
    static final long INTERVAL_MS = 66L;

    private final long intervalMs;
    private final LongSupplier clock;
    private final BiConsumer<Runnable, Long> schedule;
    private final Consumer<Runnable> cancel;
    private final Runnable flush;
    private final Runnable task = this::onTick;
    private boolean flushedOnce;
    private long lastFlushAt;
    private long scheduledAt = -1L;
    private boolean pending;

    CaptionCoalescer(LongSupplier clock, BiConsumer<Runnable, Long> schedule,
                     Consumer<Runnable> cancel, Runnable flush) {
        this(INTERVAL_MS, clock, schedule, cancel, flush);
    }

    CaptionCoalescer(long intervalMs, LongSupplier clock, BiConsumer<Runnable, Long> schedule,
                     Consumer<Runnable> cancel, Runnable flush) {
        this.intervalMs = intervalMs;
        this.clock = clock;
        this.schedule = schedule;
        this.cancel = cancel;
        this.flush = flush;
    }

    void submit(boolean immediate) {
        if (immediate) {
            flushNow();
            return;
        }
        if (pending) return;
        long now = clock.getAsLong();
        long elapsed = flushedOnce ? now - lastFlushAt : intervalMs;
        long wait = Math.min(intervalMs, Math.max(0L, intervalMs - elapsed));
        if (wait == 0L) {
            flushedOnce = true;
            lastFlushAt = now;
            flush.run();
        } else {
            pending = true;
            scheduledAt = now + wait;
            schedule.accept(task, wait);
        }
    }

    void flushNow() {
        cancelPending();
        flushedOnce = true;
        lastFlushAt = clock.getAsLong();
        flush.run();
    }

    void cancelPending() {
        if (!pending) return;
        pending = false;
        cancel.accept(task);
    }

    boolean isPending() {
        return pending;
    }

    long scheduledAt() {
        return scheduledAt;
    }

    private void onTick() {
        if (!pending) return;
        pending = false;
        flushedOnce = true;
        lastFlushAt = clock.getAsLong();
        flush.run();
    }
}
