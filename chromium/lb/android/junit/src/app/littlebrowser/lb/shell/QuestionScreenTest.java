// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import androidx.activity.ComponentActivity;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

/** What every first-run question does; each one's own test has its setting. */
@RunWith(BaseRobolectricTestRunner.class)
public class QuestionScreenTest {
    private static final int[] CHOICES = {R.string.lb_lock_ask_off, R.string.lb_lock_ask_on};

    private ComponentActivity mActivity;
    private final List<Integer> mUsed = new ArrayList<>();
    private final List<Boolean> mAsking = new ArrayList<>();
    private int mDone;

    private QuestionScreen question(int chosen) {
        return new QuestionScreen(
                mActivity,
                R.string.lb_lock_ask_title,
                R.string.lb_lock_ask_intro,
                CHOICES,
                chosen,
                () -> mDone++) {
            @Override
            void onUse(int index) {
                mUsed.add(index);
            }

            @Override
            void onAsking(boolean asking) {
                mAsking.add(asking);
            }
        };
    }

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(ComponentActivity.class).setup().get();
    }

    @Test
    public void useThisAndBackTakeTheChoiceShown() {
        QuestionScreen question = question(1);
        question.show();
        question.use();
        question.chooseForTesting(0);
        mActivity.getOnBackPressedDispatcher().onBackPressed();
        assertEquals(List.of(1, 0), mUsed);
        // Taking it is the question's to do: it stays until that says it is answered.
        assertTrue(question.isShown());
        assertEquals(0, mDone);
    }

    @Test
    public void noChoiceIsSaidAsNone() {
        QuestionScreen question = question(-1);
        question.show();
        question.use();
        assertEquals(List.of(-1), mUsed);
    }

    @Test
    public void answeredItClosesOnceAndTheNextComes() {
        QuestionScreen question = question(0);
        question.show();
        question.show();
        assertEquals(List.of(true), mAsking);
        question.dismiss();
        question.dismiss();
        assertFalse(question.isShown());
        assertNull(question.viewForTesting().getParent());
        assertFalse(mActivity.getOnBackPressedDispatcher().hasEnabledCallbacks());
        assertEquals(List.of(true, false), mAsking);
        assertEquals(1, mDone);
    }

    @Test
    public void aWindowThatGoesFirstDoesntBringTheNext() {
        QuestionScreen question = question(0);
        question.show();
        question.abandon();
        assertFalse(question.isShown());
        assertEquals(List.of(true, false), mAsking);
        assertEquals(0, mDone);
        question.dismiss();
        assertEquals(0, mDone);
    }
}
