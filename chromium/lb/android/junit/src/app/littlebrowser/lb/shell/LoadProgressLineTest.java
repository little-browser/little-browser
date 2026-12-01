// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.animation.ValueAnimator;
import android.app.Activity;
import android.graphics.Color;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.shadows.ShadowLooper;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.tabs.LoadProgress;
import app.littlebrowser.lb.tabs.LoadProgressJni;

import java.util.concurrent.TimeUnit;

/**
 * The load progress line on Android: it shows the shown page's load as lb-core's rules say, grows
 * and fades in their times, jumps with reduced motion, and tells the window to draw it again.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class LoadProgressLineTest {
    /** lb-core's rules (lb_core::load_progress), for the line to animate. */
    static final class Rules implements LoadProgress.Natives {
        @Override
        public int height() {
            return 2;
        }

        @Override
        public long growMs() {
            return 200;
        }

        @Override
        public long fadeMs() {
            return 250;
        }

        private static double clamped(double p) {
            return Math.max(0, Math.min(1, p));
        }

        @Override
        public double[] reset(boolean loading, double progress) {
            return loading ? new double[] {1, clamped(progress), 0} : new double[] {0, 0, 0};
        }

        @Override
        public double[] update(
                boolean visible,
                double fraction,
                boolean finishing,
                boolean loading,
                double progress) {
            if (loading) {
                if (!visible || finishing) return reset(true, progress);
                return new double[] {1, Math.max(fraction, clamped(progress)), 0};
            }
            if (visible && !finishing) return new double[] {1, 1, 1};
            return new double[] {visible ? 1 : 0, fraction, finishing ? 1 : 0};
        }

        @Override
        public double[] fadedOut(boolean visible, double fraction, boolean finishing) {
            if (finishing) return new double[] {0, 0, 0};
            return new double[] {visible ? 1 : 0, fraction, 0};
        }
    }

    private Activity mActivity;
    private LoadProgressLine mLine;
    private int mChanges;

    @Before
    public void setUp() {
        LoadProgressJni.setInstanceForTesting(new Rules());
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        mLine = LoadProgressLine.attach(mActivity);
        mLine.setOnChange(() -> mChanges++);
    }

    @After
    public void tearDown() throws Exception {
        setDurationScale(1);
    }

    /** Android's animator duration scale, 0 for reduced motion (a hidden framework method). */
    private static void setDurationScale(float scale) throws Exception {
        ValueAnimator.class.getMethod("setDurationScale", float.class).invoke(null, scale);
    }

    /** Lets {@code ms} go by, a frame at a time, for the animations to run. */
    private static void wait(int ms) {
        for (int t = 0; t < ms; t += 16) {
            ShadowLooper.idleMainLooper(16, TimeUnit.MILLISECONDS);
        }
    }

    private float fraction() {
        return LoadProgressLine.fractionOf(mActivity);
    }

    private float alpha() {
        return LoadProgressLine.alphaOf(mActivity);
    }

    @Test
    public void nothingShowsWhileNothingLoads() {
        assertSame(mLine, LoadProgressLine.of(mActivity));
        mLine.update(false, 1);
        assertEquals(0, fraction(), 0);
        assertEquals(0, alpha(), 0);
    }

    @Test
    public void itGrowsWithTheLoadInItsTime() {
        mLine.update(true, 0.1);
        // A new load shows at its progress straight away.
        assertEquals(0.1f, fraction(), 0.001f);
        assertEquals(1, alpha(), 0);
        // It grows there, not at once.
        mLine.update(true, 0.6);
        assertEquals(0.1f, fraction(), 0.001f);
        wait(300);
        assertEquals(0.6f, fraction(), 0.001f);
        assertTrue(mChanges > 2);
    }

    @Test
    public void itNeverRunsBackDuringALoad() {
        mLine.update(true, 0.7);
        mLine.update(true, 0.1);
        wait(300);
        assertEquals(0.7f, fraction(), 0.001f);
    }

    @Test
    public void aDoneLoadFillsThenFadesOut() {
        mLine.update(true, 0.4);
        mLine.update(false, 1);
        // It fills, then fades: not gone at once.
        assertEquals(0.4f, fraction(), 0.001f);
        assertEquals(1, alpha(), 0);
        wait(600);
        assertEquals(0, alpha(), 0);
        assertEquals(0, fraction(), 0);
        // Gone: the next load starts from its own progress.
        mLine.update(true, 0.2);
        assertEquals(0.2f, fraction(), 0.001f);
        assertEquals(1, alpha(), 0);
    }

    @Test
    public void aLoadStartingWhileTheLastFadesStartsOver() {
        mLine.update(true, 0.5);
        mLine.update(false, 1);
        wait(300);
        mLine.update(true, 0.1);
        assertEquals(0.1f, fraction(), 0.001f);
        assertEquals(1, alpha(), 0);
        // The old fade doesn't hide it.
        wait(400);
        assertEquals(0.1f, fraction(), 0.001f);
        assertEquals(1, alpha(), 0);
    }

    @Test
    public void anotherTabShownShowsItsLoadStraightAway() {
        mLine.update(true, 0.9);
        mLine.show(true, 0.3);
        assertEquals(0.3f, fraction(), 0.001f);
        assertEquals(1, alpha(), 0);
        // A loaded tab: nothing, without a fade.
        mLine.show(false, 1);
        assertEquals(0, fraction(), 0);
        assertEquals(0, alpha(), 0);
    }

    @Test
    public void withReducedMotionItJumpsAndGoesWithoutAFade() throws Exception {
        setDurationScale(0);
        mLine.update(true, 0.1);
        mLine.update(true, 0.6);
        assertEquals(0.6f, fraction(), 0.001f);
        mLine.update(false, 1);
        assertEquals(0, fraction(), 0);
        assertEquals(0, alpha(), 0);
    }

    @Test
    public void itTakesTheSpacesColour() {
        assertEquals(Color.GRAY, LoadProgressLine.colorOf(mActivity));
        mLine.setColor(Color.RED);
        assertEquals(Color.RED, LoadProgressLine.colorOf(mActivity));
        int changes = mChanges;
        mLine.setColor(Color.RED);
        assertEquals(changes, mChanges);
    }

    @Test
    public void itRunsAboveAFramedPageOrAlongTheBarsEdge() {
        assertEquals(LoadProgressLine.EDGE_ABOVE, LoadProgressLine.edge(true, false));
        assertEquals(LoadProgressLine.EDGE_ABOVE, LoadProgressLine.edge(true, true));
        assertEquals(LoadProgressLine.EDGE_BOTTOM, LoadProgressLine.edge(false, true));
        assertEquals(LoadProgressLine.EDGE_TOP, LoadProgressLine.edge(false, false));
        float density = mActivity.getResources().getDisplayMetrics().density;
        assertEquals(Math.round(2 * density), LoadProgressLine.heightPx(mActivity));
        assertEquals(
                Math.round(LoadProgressLine.GAP_DP * density), LoadProgressLine.gapPx(mActivity));
    }

    @Test
    public void destroyTakesItOff() {
        mLine.update(true, 0.5);
        mLine.destroy();
        assertNull(LoadProgressLine.of(mActivity));
        assertEquals(0, fraction(), 0);
        assertEquals(0, alpha(), 0);
        assertEquals(Color.GRAY, LoadProgressLine.colorOf(mActivity));
        assertEquals(0, LoadProgressLine.fractionOf(null), 0);
    }
}
