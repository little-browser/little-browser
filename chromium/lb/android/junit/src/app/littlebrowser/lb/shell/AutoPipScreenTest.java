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

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.content_public.browser.WebContents;

import app.littlebrowser.lb.media.AutoPip;

import java.util.ArrayList;
import java.util.List;

/**
 * First run's auto-PiP question: asked once per profile with the profile's setting chosen (on, by
 * default); Use this sets the choice, and so does Back: it can't be skipped, and there's no Not
 * now. The next question follows each way. It counts as asked once answered, and one window asks
 * at a time. A profile asked before (or one whose setting sync brings) goes straight on, and so
 * does a profile set up before the update that brought auto-PiP only once it has answered: that
 * rule is lb_unittests' AutoPipQuestionTest.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class AutoPipScreenTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private Profile mProfile;
    @Mock private Profile mOtherProfile;

    /** A profile's auto-PiP setting and question, as native keeps them. */
    static final class FakeAutoPip implements AutoPip.Natives {
        boolean on = true;
        boolean asked;

        @Override
        public boolean shouldAsk(Profile profile) {
            return !asked;
        }

        @Override
        public void markAsked(Profile profile) {
            asked = true;
        }

        @Override
        public boolean isOn(Profile profile) {
            return on;
        }

        @Override
        public void setOn(Profile profile, boolean on) {
            this.on = on;
        }

        @Override
        public boolean canPopOutOnLeave(WebContents tab) {
            return false;
        }
    }

    private ComponentActivity mActivity;
    private FakeAutoPip mAutoPip;
    private int mDone;
    private final List<AutoPipScreen> mScreens = new ArrayList<>();

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(ComponentActivity.class).setup().get();
        mAutoPip = new FakeAutoPip();
        AutoPip.setNativesForTesting(mAutoPip);
    }

    // A screen left up would count as another window asking, in later tests.
    @After
    public void tearDown() {
        for (AutoPipScreen screen : mScreens) screen.abandon();
    }

    private AutoPipScreen ask() {
        AutoPipScreen screen = AutoPipScreen.maybeShow(mActivity, mProfile, () -> mDone++);
        if (screen != null) mScreens.add(screen);
        return screen;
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
    public void askedOnceWithOnChosen() {
        AutoPipScreen screen = ask();
        assertNotNull(screen);
        assertTrue(screen.isShown());
        // Not asked until answered.
        assertFalse(mAutoPip.asked);
        assertEquals(0, mDone);
        List<RadioButton> choices = views(screen.viewForTesting(), RadioButton.class);
        assertEquals(2, choices.size());
        assertEquals("Pop out playing videos", choices.get(0).getText().toString());
        assertEquals("Don’t pop them out", choices.get(1).getText().toString());
        assertTrue(choices.get(0).isChecked());
        // Another window doesn't ask it too while this one does: it goes straight on.
        assertNull(ask());
        assertEquals(1, mDone);
        // Another profile's window asks its own.
        AutoPipScreen other = AutoPipScreen.maybeShow(mActivity, mOtherProfile, () -> {});
        assertNotNull(other);
        mScreens.add(other);
        // Answered: asked, and the next window goes straight on.
        button(screen.viewForTesting(), "Use this").performClick();
        assertTrue(mAutoPip.asked);
        assertTrue(mAutoPip.on);
        assertEquals(2, mDone);
        assertNull(ask());
        assertEquals(3, mDone);
    }

    @Test
    public void itOpensOnTheProfilesSetting() {
        mAutoPip.on = false;
        AutoPipScreen screen = ask();
        List<RadioButton> choices = views(screen.viewForTesting(), RadioButton.class);
        assertFalse(choices.get(0).isChecked());
        assertTrue(choices.get(1).isChecked());
    }

    @Test
    public void useThisSetsTheChoice() {
        AutoPipScreen screen = ask();
        screen.chooseForTesting(1);
        button(screen.viewForTesting(), "Use this").performClick();
        assertFalse(mAutoPip.on);
        assertFalse(screen.isShown());
        assertEquals(1, mDone);
    }

    @Test
    public void thereIsNoNotNowAndBackUsesTheChoice() {
        AutoPipScreen screen = ask();
        for (Button b : views(screen.viewForTesting(), Button.class)) {
            assertFalse(b.getText().toString().equals("Not now"));
        }
        screen.chooseForTesting(1);
        mActivity.getOnBackPressedDispatcher().onBackPressed();
        assertFalse(screen.isShown());
        assertFalse(mAutoPip.on);
        assertTrue(mAutoPip.asked);
        assertEquals(1, mDone);
    }

    // The window going before an answer (recreated, or the app ended): no next question, and it
    // isn't asked yet, so the next window asks it again, with any choice tapped not taken.
    @Test
    public void abandoningAsksNothingNextAndLeavesItToAskAgain() {
        AutoPipScreen screen = ask();
        screen.chooseForTesting(1);
        screen.abandon();
        assertFalse(screen.isShown());
        assertEquals(0, mDone);
        assertFalse(mAutoPip.asked);
        assertTrue(mAutoPip.on);
        AutoPipScreen again = ask();
        assertNotNull(again);
        assertTrue(again.isShown());
    }

    @Test
    public void notAskedGoesStraightOn() {
        mAutoPip.asked = true;
        assertNull(ask());
        assertEquals(1, mDone);
    }
}
