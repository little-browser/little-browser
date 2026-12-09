// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.RadioButton;

import androidx.activity.ComponentActivity;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.spaces.ArchiveStore;

import java.util.ArrayList;
import java.util.List;

/**
 * First run's auto-archive question: asked once per browser with the setting chosen; Use this
 * sets the choice, and so does Back: it can't be skipped, and there's no Not now. The next question
 * follows each way.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class AutoArchiveScreenTest {
    private ComponentActivity mActivity;
    private LbPhoneShellTest.FakeArchive mArchive;
    private int mDone;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(ComponentActivity.class).setup().get();
        mArchive = new LbPhoneShellTest.FakeArchive();
        ArchiveStore.setNativesForTesting(mArchive);
    }

    private static <T extends View> List<T> views(View view, Class<T> type) {
        List<T> found = new ArrayList<>();
        collect(view, type, found);
        return found;
    }

    private static <T extends View> void collect(View view, Class<T> type, List<T> found) {
        if (type.isInstance(view)) found.add(type.cast(view));
        if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) collect(group.getChildAt(i), type, found);
        }
    }

    private static Button button(View root, String label) {
        for (Button button : views(root, Button.class)) {
            if (!(button instanceof RadioButton) && button.getText().toString().equals(label)) {
                return button;
            }
        }
        throw new AssertionError("no button " + label);
    }

    @Test
    public void askedOnceWithTheSettingChosen() {
        AutoArchiveScreen screen = AutoArchiveScreen.maybeShow(mActivity, () -> mDone++);
        assertNotNull(screen);
        assertTrue(screen.isShown());
        assertTrue(mArchive.asked);
        assertEquals(0, mDone);
        List<RadioButton> choices = views(screen.viewForTesting(), RadioButton.class);
        assertEquals(4, choices.size());
        assertEquals("24 hours", choices.get(0).getText().toString());
        assertEquals("7 days", choices.get(1).getText().toString());
        assertEquals("30 days", choices.get(2).getText().toString());
        assertEquals("Never", choices.get(3).getText().toString());
        assertTrue(choices.get(1).isChecked());
        // Asked: the next window goes straight on.
        assertNull(AutoArchiveScreen.maybeShow(mActivity, () -> mDone++));
        assertEquals(1, mDone);
    }

    @Test
    public void useThisSetsTheChoice() {
        AutoArchiveScreen screen = AutoArchiveScreen.maybeShow(mActivity, () -> mDone++);
        screen.chooseForTesting(2);
        button(screen.viewForTesting(), "Use this").performClick();
        assertEquals(ArchiveStore.MONTH, mArchive.setting);
        assertFalse(screen.isShown());
        assertEquals(1, mDone);
    }

    @Test
    public void thereIsNoNotNowAndBackUsesTheChoice() {
        AutoArchiveScreen screen = AutoArchiveScreen.maybeShow(mActivity, () -> mDone++);
        for (Button b : views(screen.viewForTesting(), Button.class)) {
            assertFalse(b.getText().toString().equals("Not now"));
        }
        screen.chooseForTesting(3);
        mActivity.getOnBackPressedDispatcher().onBackPressed();
        assertFalse(screen.isShown());
        assertEquals(ArchiveStore.NEVER, mArchive.setting);
        assertEquals(1, mDone);
    }

    // The window going before an answer: no next question.
    @Test
    public void abandoningAsksNothingNext() {
        AutoArchiveScreen screen = AutoArchiveScreen.maybeShow(mActivity, () -> mDone++);
        screen.abandon();
        assertFalse(screen.isShown());
        assertEquals(0, mDone);
    }
}
