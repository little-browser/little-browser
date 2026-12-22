// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.graphics.Color;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.browser_controls.BottomControlsLayer;
import org.chromium.chrome.browser.browser_controls.BottomControlsStacker;
import org.chromium.chrome.browser.browser_controls.BottomControlsStacker.LayerScrollBehavior;
import org.chromium.chrome.browser.browser_controls.BottomControlsStacker.LayerType;
import org.chromium.chrome.browser.browser_controls.BottomControlsStacker.LayerVisibility;
import org.chromium.chrome.browser.browser_controls.TopControlLayer;
import org.chromium.chrome.browser.browser_controls.TopControlsStacker;
import org.chromium.chrome.browser.browser_controls.TopControlsStacker.ScrollBehavior;
import org.chromium.chrome.browser.browser_controls.TopControlsStacker.TopControlType;
import org.chromium.chrome.browser.browser_controls.TopControlsStacker.TopControlVisibility;
import org.chromium.content_public.browser.WebContents;

/**
 * The page's frame on a tablet with the sidebar (docs/ux.md §2 and §10, Tablets): the page is
 * inset {@link #MARGIN_DP} on every side, on the window's colour, with rounded corners and a soft
 * shadow. Above and
 * below the page the margins are browser controls of their own, so the page and its touches move
 * as with any control (page-frame.patch adds their types); on the left and right they are the
 * page's offset and width, which the window's compositor takes from {@link #sideMarginPx}. The
 * window makes it (sidebar-toolbar.patch) and turns it on while the sidebar shows vertical tabs,
 * but in fullscreen.
 */
@NullMarked
public final class PageFrame {
    /** The page's margin on every side, as on the desktop. */
    public static final int MARGIN_DP = 8;

    /** The page's corner radius, as on the desktop. */
    public static final int CORNER_DP = 8;

    /** How far the page's soft shadow reaches on the window, as on the desktop. */
    public static final int SHADOW_DP = 3;

    /**
     * The frame as the page's scene last drew it (StaticLayout, page-frame.patch), to draw it again
     * only when it differs.
     */
    public static final class Drawn {
        private float mCorner;
        private int mColor;
        private int mWidth;
        private int mHeight;

        /**
         * Whether the frame differs from the last one drawn, and takes it as drawn: other corners
         * ({@code corner}, 0 unframed) or window colour, or, framed, another size of {@code page}.
         * The frame clips the page to its size (page-frame-native.patch), which changes with the
         * sidebar's width and the window's. The size is in dp, rounded, as its contents give it:
         * the clip may be a pixel off.
         */
        public boolean changes(float corner, int color, @Nullable WebContents page) {
            boolean sized = corner > 0 && page != null && !page.isDestroyed();
            int width = sized ? page.getWidth() : 0;
            int height = sized ? page.getHeight() : 0;
            if (corner == mCorner && color == mColor && width == mWidth && height == mHeight) {
                return false;
            }
            mCorner = corner;
            mColor = color;
            mWidth = width;
            mHeight = height;
            return true;
        }
    }

    private final Activity mActivity;
    private final TopControlsStacker mTop;
    private final BottomControlsStacker mBottom;
    private boolean mActive;
    private @Nullable Runnable mOnChange;

    private final TopControlLayer mTopMargin =
            new TopControlLayer() {
                @Override
                public int getTopControlType() {
                    return TopControlType.LB_PAGE_FRAME;
                }

                @Override
                public int getTopControlHeight() {
                    return marginPx();
                }

                @Override
                public int getTopControlVisibility() {
                    return mActive ? TopControlVisibility.VISIBLE : TopControlVisibility.HIDDEN;
                }

                @Override
                public int getScrollBehavior() {
                    return ScrollBehavior.NEVER_SCROLLABLE;
                }
            };

    private final BottomControlsLayer mBottomMargin =
            new BottomControlsLayer() {
                @Override
                public int getType() {
                    return LayerType.LB_PAGE_FRAME;
                }

                @Override
                public int getScrollBehavior() {
                    return LayerScrollBehavior.NEVER_SCROLL_OFF;
                }

                @Override
                public int getHeight() {
                    return marginPx();
                }

                @Override
                public int getLayerVisibility() {
                    return mActive ? LayerVisibility.VISIBLE : LayerVisibility.HIDDEN;
                }
            };

    /** Adds the frame to {@code activity}'s window, off until {@link #setActive}. */
    public static PageFrame attach(
            Activity activity, TopControlsStacker top, BottomControlsStacker bottom) {
        PageFrame frame = new PageFrame(activity, top, bottom);
        top.addControl(frame.mTopMargin);
        bottom.addLayer(frame.mBottomMargin);
        activity.getWindow().getDecorView().setTag(R.id.lb_page_frame, frame);
        return frame;
    }

    private PageFrame(Activity activity, TopControlsStacker top, BottomControlsStacker bottom) {
        mActivity = activity;
        mTop = top;
        mBottom = bottom;
    }

    /**
     * Runs {@code onChange} whenever the frame comes or goes or its colour changes, for the window
     * to place the page and colour the system bars again.
     */
    public void setOnChange(@Nullable Runnable onChange) {
        mOnChange = onChange;
    }

    /** Frames the page (true), while the sidebar shows, or gives it the whole window again. */
    public void setActive(boolean active) {
        if (mActive == active) return;
        mActive = active;
        mTop.requestLayerUpdatePost(false);
        mBottom.requestLayerUpdate(false);
        if (mOnChange != null) mOnChange.run();
    }

    /** Whether the page in {@code activity}'s window is framed now. */
    /**
     * The Peek sheet's span on a tablet (docs/ux.md §10, Tablets), as the desktop's Peek: 8%
     * narrower on each side than the page area, which starts {@code pageLeft} px into the window,
     * and centred on it. The sheet's container starts {@code containerLeft} px into the window,
     * maybe already beside the sidebar, and is {@code width} px wide. Its left edge in the
     * container and its width, in px.
     */
    public static int[] peekSpan(int pageLeft, int containerLeft, int width) {
        int left = Math.max(0, pageLeft - containerLeft);
        int page = Math.max(0, width - left);
        int side = Math.round(page * PEEK_SIDE);
        return new int[] {left + side, page - 2 * side};
    }

    /** How much narrower than the page area Peek is on each side. */
    static final float PEEK_SIDE = 0.08f;

    public static boolean isFramed(@Nullable Activity activity) {
        PageFrame frame = of(activity);
        return frame != null && frame.mActive;
    }

    /** The window's colour around the page changed (the shown space's): draws it again. */
    static void colorChanged(Activity activity) {
        PageFrame frame = of(activity);
        if (frame != null && frame.mActive && frame.mOnChange != null) frame.mOnChange.run();
    }

    public boolean isActive() {
        return mActive;
    }

    /** Takes the frame off the window. */
    public void destroy() {
        mOnChange = null;
        mTop.removeControl(mTopMargin);
        mBottom.removeLayer(mBottomMargin);
        mActivity.getWindow().getDecorView().setTag(R.id.lb_page_frame, null);
    }

    /**
     * The margin left and right of the page in {@code activity}'s window, in pixels: the frame's,
     * while it frames the page, otherwise none.
     */
    public static int sideMarginPx(@Nullable Activity activity) {
        PageFrame frame = of(activity);
        return frame != null && frame.mActive ? frame.marginPx() : 0;
    }

    /** The page's corner radius in {@code activity}'s window, in pixels, or 0 unframed. */
    public static float cornerRadiusPx(@Nullable Activity activity) {
        PageFrame frame = of(activity);
        if (frame == null || !frame.mActive) return 0;
        return CORNER_DP * frame.mActivity.getResources().getDisplayMetrics().density;
    }

    /** The depth of the page's shadow in {@code activity}'s window, in pixels, or 0 unframed. */
    public static int shadowPx(@Nullable Activity activity) {
        PageFrame frame = of(activity);
        if (frame == null || !frame.mActive) return 0;
        return Math.round(SHADOW_DP * frame.mActivity.getResources().getDisplayMetrics().density);
    }

    /**
     * The window's colour around the page in {@code activity}'s window: the sidebar's, which the
     * shown space tints (SidebarSpaces), as on the desktop. The status and navigation bars take it
     * too while the page is framed (page-frame.patch).
     */
    public static int colorOf(@Nullable Activity activity) {
        SidebarSpaces sidebar = activity == null ? null : SidebarSpaces.of(activity);
        return sidebar != null ? sidebar.color() : Color.WHITE;
    }

    static @Nullable PageFrame of(@Nullable Activity activity) {
        if (activity == null || activity.getWindow() == null) return null;
        Object frame = activity.getWindow().getDecorView().getTag(R.id.lb_page_frame);
        return frame instanceof PageFrame ? (PageFrame) frame : null;
    }

    private int marginPx() {
        return Math.round(MARGIN_DP * mActivity.getResources().getDisplayMetrics().density);
    }

    TopControlLayer topForTesting() {
        return mTopMargin;
    }

    BottomControlsLayer bottomForTesting() {
        return mBottomMargin;
    }
}
