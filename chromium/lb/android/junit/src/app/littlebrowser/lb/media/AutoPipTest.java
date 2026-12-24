// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.media;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.verifyNoInteractions;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.annotation.Config;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.content_public.browser.WebContents;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;

/**
 * The Java side of the auto-PiP bridge: the profile and the answer reach native as given, and
 * whether leaving the app takes it into picture-in-picture is the shown tab's answer. The question's
 * rule is tested in lb_unittests (AutoPipQuestionTest) and lb-core.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class AutoPipTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private AutoPip.Natives mNatives;
    @Mock private Profile mProfile;
    @Mock private WebContents mTab;
    private final FakeLock mLock = new FakeLock();

    @Before
    public void setUp() {
        AutoPip.setNativesForTesting(mNatives);
        BrowserLock.setNativesForTesting(mLock);
    }

    @Test
    public void whetherToAskComesFromNative() {
        doReturn(true).when(mNatives).shouldAsk(mProfile);
        assertTrue(AutoPip.shouldAsk(mProfile));
        doReturn(false).when(mNatives).shouldAsk(mProfile);
        assertFalse(AutoPip.shouldAsk(mProfile));
    }

    @Test
    public void theSettingReadsAndWritesThroughNative() {
        doReturn(true).when(mNatives).isOn(mProfile);
        assertTrue(AutoPip.isOn(mProfile));
        AutoPip.setOn(mProfile, false);
        verify(mNatives).setOn(mProfile, false);
        AutoPip.markAsked(mProfile);
        verify(mNatives).markAsked(mProfile);
    }

    @Test
    public void leavingTheAppPopsOutWhatTheShownTabWould() {
        doReturn(true).when(mNatives).canPopOutOnLeave(mTab);
        assertTrue(AutoPip.canPopOutOnLeave(mTab));
        doReturn(false).when(mNatives).canPopOutOnLeave(mTab);
        assertFalse(AutoPip.canPopOutOnLeave(mTab));
    }

    @Test
    public void noTabOrAClosedOneNeverPopsOut() {
        assertFalse(AutoPip.canPopOutOnLeave(null));
        doReturn(true).when(mTab).isDestroyed();
        assertFalse(AutoPip.canPopOutOnLeave(mTab));
        verifyNoInteractions(mNatives);
    }

    @Test
    public void aFullscreenVideoTakesTheAppAsInChromium() {
        assertTrue(AutoPip.takesAppToPictureInPicture(true, false, false, null));
        assertTrue(AutoPip.takesAppToPictureInPicture(true, true, true, mTab));
        verifyNoInteractions(mNatives);
    }

    @Test
    public void leavingTheAppTakesItForAVideoThatWouldPopOut() {
        doReturn(true).when(mNatives).canPopOutOnLeave(mTab);
        assertTrue(AutoPip.takesAppToPictureInPicture(false, true, false, mTab));
        doReturn(false).when(mNatives).canPopOutOnLeave(mTab);
        assertFalse(AutoPip.takesAppToPictureInPicture(false, true, false, mTab));
    }

    @Test
    public void onlyLeavingTheAppTakesItForAVideoThatIsntFullscreen() {
        doReturn(true).when(mNatives).canPopOutOnLeave(mTab);
        assertFalse(AutoPip.takesAppToPictureInPicture(false, false, false, mTab));
    }

    // The cover would go into the little window with it.
    @Test
    @Config(sdk = 33)
    public void theAppStaysWhileTheBrowserIsLocked() {
        doReturn(true).when(mNatives).canPopOutOnLeave(mTab);
        mLock.lock(1);
        assertFalse(AutoPip.takesAppToPictureInPicture(false, true, false, mTab));
        assertFalse(AutoPip.takesAppToPictureInPicture(true, false, false, mTab));
        mLock.lock(BrowserLock.NEVER);
        assertTrue(AutoPip.takesAppToPictureInPicture(false, true, false, mTab));
    }

    @Test
    public void theAppStaysWhenSomethingCoversTheTab() {
        doReturn(true).when(mNatives).canPopOutOnLeave(mTab);
        assertFalse(AutoPip.takesAppToPictureInPicture(false, true, true, mTab));
    }
}
