package com.skyphone.overlay.marks;

import android.view.WindowManager.LayoutParams;

/**
 * Pure touch pass-through policy for the overlay window, kept free of Android runtime state
 * so JVM tests can cover every switch combination.
 *
 * <p>InputDispatcher evaluates touch occlusion against each window's full frame rather than its
 * touchable region, and combines alpha across all visible {@code TYPE_APPLICATION_OVERLAY} windows
 * owned by the same UID as {@code 1 - prod(1 - alpha_i)}.
 */
final class OverlayWindowPolicy {
    private OverlayWindowPolicy() {}

    /** Upper bound for a single full-screen overlay window under the default 0.8 system limit. */
    static final float SINGLE_WINDOW_CAP = 0.79f;

    /** Headroom absorbing half-precision rounding before InputDispatcher compares opacity. */
    private static final float ROUNDING_HEADROOM = 0.99f;

    /** Below 0.1% opacity a window cannot usefully render, so keep it fully transparent. */
    private static final float MIN_USABLE_OPACITY = 0.001f;

    static final int BASE_FLAGS = LayoutParams.FLAG_NOT_FOCUSABLE
            | LayoutParams.FLAG_NOT_TOUCH_MODAL
            | LayoutParams.FLAG_LAYOUT_IN_SCREEN
            | LayoutParams.FLAG_HARDWARE_ACCELERATED;

    static int windowFlags(boolean touchable) {
        return touchable ? BASE_FLAGS : BASE_FLAGS | LayoutParams.FLAG_NOT_TOUCHABLE;
    }

    /**
     * Flags for the temporary, snug text-command window only. It drops {@code FLAG_NOT_FOCUSABLE}
     * so the IME can target it, stays non-modal so outside touches reach the app below, and is
     * removed outright when editing ends; persistent overlay windows keep {@link #windowFlags}.
     */
    static int composerFlags() {
        return LayoutParams.FLAG_NOT_TOUCH_MODAL
                | LayoutParams.FLAG_LAYOUT_IN_SCREEN
                | LayoutParams.FLAG_HARDWARE_ACCELERATED;
    }

    static float alphaCap(float maxObscuringOpacity) {
        if (!Float.isFinite(maxObscuringOpacity) || maxObscuringOpacity < MIN_USABLE_OPACITY) {
            return 0f;
        }
        return Math.min(SINGLE_WINDOW_CAP, maxObscuringOpacity * ROUNDING_HEADROOM);
    }

    /**
     * Interactive windows stay invisible until their bounded touch region is applied.
     * Annotation-only windows stay invisible while empty so an idle board consumes none of
     * this UID's obscuring-opacity budget.
     */
    static float windowAlpha(boolean interactive, boolean touchRegionReady,
                             boolean hasVisibleContent, float maxObscuringOpacity) {
        if (interactive && !touchRegionReady) return 0f;
        if (!interactive && !hasVisibleContent) return 0f;
        return alphaCap(maxObscuringOpacity);
    }

    /** A full-screen window may only clear {@code FLAG_NOT_TOUCHABLE} over a bounded region. */
    static boolean canActivateControls(boolean hasControls, boolean touchRegionSupported,
                                       boolean touchRegionReady, float alpha) {
        return hasControls && touchRegionSupported && touchRegionReady
                && Float.isFinite(alpha) && alpha > 0f;
    }

    /** Matches InputDispatcher's per-UID combined obscuring opacity. */
    static float combinedOpacity(float... alphas) {
        if (alphas == null) return 0f;
        double transparency = 1.0;
        for (float alpha : alphas) {
            if (!Float.isFinite(alpha)) continue;
            transparency *= 1.0 - Math.max(0.0, Math.min(1.0, alpha));
        }
        return (float) (1.0 - transparency);
    }

    /**
     * Splits the obscuring-opacity budget across {@code windows} overlapping full-screen overlay
     * windows from this UID so their combined opacity stays within the system limit.
     */
    static float allocateOpacityBudget(float maxObscuringOpacity, int windows) {
        float cap = alphaCap(maxObscuringOpacity);
        if (cap <= 0f || windows <= 0) return 0f;
        if (windows == 1) return cap;
        double perWindow = 1.0 - Math.pow(1.0 - cap, 1.0 / windows);
        return (float) (perWindow * ROUNDING_HEADROOM);
    }
}
