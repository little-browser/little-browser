// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

/**
 * The bar's space button (docs/ux.md §10: the space icon, left of the address), which is
 * Chromium's home button showing the space's emoji instead of the house: tapping it opens the
 * spaces sheet (android/patches/phone-shell.patch).
 */
@NullMarked
public final class SpaceButton {
    private SpaceButton() {}

    /** Shows {@code space} on {@code button}. */
    public static void show(View button, Space space) {
        // The space's tint on the bar: a disc in its colour behind the emoji.
        paint(
                button,
                button.getContext().getString(R.string.lb_space_button, space.name),
                space.icon,
                withAlpha(SpaceStore.tint(space.hue), 0x55));
    }

    /** The disc behind 🕶 while the incognito tabs are shown on a phone. */
    static final int INCOGNITO_DISC = 0xFF4A4356;

    /** Shows the incognito tabs on {@code button}: 🕶 on a dark disc, as their bar is dark. */
    public static void showIncognito(View button) {
        paint(
                button,
                button.getContext().getString(R.string.lb_incognito_tabs),
                "🕶",
                INCOGNITO_DISC);
    }

    private static void paint(View button, String description, String emoji, int discColor) {
        button.setContentDescription(description);
        if (!(button instanceof ImageView)) return;
        ImageView image = (ImageView) button;
        // The theme's tint stays on the button: Chromium's toolbar reads it back when it
        // snapshots the bar. The emoji ignores it and keeps its own colours.
        image.setImageDrawable(new EmojiDrawable(emoji));
        // Round however wide the button is; the phone bar's insets carry over.
        DiscDrawable disc = new DiscDrawable(discColor);
        if (image.getBackground() instanceof DiscDrawable before) disc.setInsets(before.insets());
        image.setBackground(disc);
    }

    /** The phone bar's space button's width, its disc's diameter and the gap before the disc. */
    static final int PHONE_WIDTH_DP = 60;

    static final int PHONE_DISC_DP = 40;
    static final int PHONE_EDGE_DP = 12;

    /**
     * Lays the space button out for the phone's bar (docs/ux.md §10): its disc off the screen's
     * edge, with a gap between it and the address, which starts where the button ends.
     */
    public static void fitPhoneBar(View button) {
        float density = button.getResources().getDisplayMetrics().density;
        int width = Math.round(PHONE_WIDTH_DP * density);
        ViewGroup.LayoutParams params = button.getLayoutParams();
        if (params != null && params.width != width) {
            params.width = width;
            button.setLayoutParams(params);
        }
        // Chromium's address starts under the button, its status icon (the search engine's, on a
        // new tab page) unseen there: the button is above it, so a tap is the button's.
        button.setOutlineProvider(null);
        button.setTranslationZ(density);
        if (button.getBackground() instanceof DiscDrawable disc) {
            int edge = Math.round(PHONE_EDGE_DP * density);
            int right = width - edge - Math.round(PHONE_DISC_DP * density);
            disc.setInsets(new int[] {edge, 0, right, 0});
        }
    }

    /** The largest circle that fits {@code bounds}, centred in them: its square bounds. */
    static Rect discBounds(Rect bounds) {
        int size = Math.min(bounds.width(), bounds.height());
        int left = bounds.left + (bounds.width() - size) / 2;
        int top = bounds.top + (bounds.height() - size) / 2;
        return new Rect(left, top, left + size, top + size);
    }

    /** A disc in one colour, round in any bounds (an oval shape would stretch with the button). */
    static final class DiscDrawable extends Drawable {
        private final Paint mPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private int[] mInsets = new int[4];

        DiscDrawable(int argb) {
            mPaint.setColor(argb);
        }

        int color() {
            return mPaint.getColor();
        }

        /** Space kept clear inside its bounds, {left, top, right, bottom}: the disc fits the rest. */
        void setInsets(int[] insets) {
            mInsets = insets.clone();
            invalidateSelf();
        }

        int[] insets() {
            return mInsets.clone();
        }

        /** Where the disc is drawn: the largest square, centred, in its bounds less the insets. */
        Rect disc() {
            Rect bounds = getBounds();
            return discBounds(
                    new Rect(
                            bounds.left + mInsets[0],
                            bounds.top + mInsets[1],
                            bounds.right - mInsets[2],
                            bounds.bottom - mInsets[3]));
        }

        @Override
        public void draw(Canvas canvas) {
            Rect disc = disc();
            if (disc.isEmpty()) return;
            canvas.drawCircle(disc.exactCenterX(), disc.exactCenterY(), disc.width() / 2f, mPaint);
        }

        @Override
        public void setAlpha(int alpha) {
            mPaint.setAlpha(alpha);
        }

        @Override
        public void setColorFilter(@Nullable ColorFilter filter) {}

        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }

    /** {@code argb} with its alpha replaced. */
    static int withAlpha(int argb, int alpha) {
        return (argb & 0x00ffffff) | (alpha << 24);
    }

    /**
     * A drawable of one emoji, centred and as big as the drawable's bounds allow, in the emoji's
     * own colours whatever the button's tint. Its own size is a toolbar icon's, 24 dp, so it looks
     * the same on every screen density.
     */
    static final class EmojiDrawable extends Drawable {
        static final int SIZE_DP = 24;

        private final String mEmoji;
        private final int mSize =
                Math.round(SIZE_DP * Resources.getSystem().getDisplayMetrics().density);
        private final Paint mPaint = new Paint(Paint.ANTI_ALIAS_FLAG);

        EmojiDrawable(String emoji) {
            mEmoji = emoji;
            mPaint.setTextAlign(Paint.Align.CENTER);
        }

        String emoji() {
            return mEmoji;
        }

        @Override
        public void draw(Canvas canvas) {
            Rect bounds = getBounds();
            if (bounds.isEmpty()) return;
            mPaint.setTextSize(bounds.height() * 0.8f);
            Paint.FontMetrics metrics = mPaint.getFontMetrics();
            float y = bounds.exactCenterY() - (metrics.ascent + metrics.descent) / 2;
            canvas.drawText(mEmoji, bounds.exactCenterX(), y, mPaint);
        }

        @Override
        public int getIntrinsicWidth() {
            return mSize;
        }

        @Override
        public int getIntrinsicHeight() {
            return mSize;
        }

        @Override
        public void setAlpha(int alpha) {
            mPaint.setAlpha(alpha);
        }

        @Override
        public void setColorFilter(@Nullable ColorFilter filter) {}

        @Override
        public void setTintList(@Nullable ColorStateList tint) {}

        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }
}
