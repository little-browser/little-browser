// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.keyboard_accessory;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotSame;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.mockito.Mockito.when;

import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.build.annotations.Nullable;
import org.chromium.content_public.browser.WebContents;
import org.chromium.content_public.browser.WebContentsObserver;

import java.lang.reflect.Field;
import java.util.Map;

/**
 * The keyboard accessory's state for contents that are gone is let go of
 * (android/patches/platform-autofill-live.patch): a tab whose autofill changes makes its contents
 * again while it stays open, so the tab's closing doesn't let go of the old contents' state.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class ManualFillingStateCacheRenewTest {
    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock(extraInterfaces = WebContentsObserver.Observable.class)
    private WebContents mOldContents;
    @Mock(extraInterfaces = WebContentsObserver.Observable.class)
    private WebContents mNewContents;
    @Mock(extraInterfaces = WebContentsObserver.Observable.class)
    private WebContents mOtherTabsContents;

    private final ManualFillingStateCache mCache = new ManualFillingStateCache();

    @Test
    public void theStateOfContentsThatAreGoneIsLetGo() {
        ManualFillingState oldState = mCache.getStateFor(mOldContents);
        ManualFillingState otherState = mCache.getStateFor(mOtherTabsContents);

        // The tab made its contents again and the old ones were destroyed.
        when(mOldContents.isDestroyed()).thenReturn(true);
        mCache.getStateFor(mNewContents);

        Map<WebContents, ManualFillingState> held = held();
        assertEquals(2, held.size());
        assertEquals(true, held.containsKey(mNewContents));
        assertEquals(true, held.containsKey(mOtherTabsContents));
        // The old state is destroyed too: it no longer watches its contents.
        assertNull(watched(oldState));
        assertSame(mOtherTabsContents, watched(otherState));
    }

    @Test
    public void aLookUpThatFindsItsStateStillLetsTheGoneOnesGo() {
        mCache.getStateFor(mOtherTabsContents);
        ManualFillingState oldState = mCache.getStateFor(mOldContents);
        when(mOldContents.isDestroyed()).thenReturn(true);

        mCache.getStateFor(mOtherTabsContents);

        assertEquals(false, held().containsKey(mOldContents));
        assertEquals(1, held().size());
        assertNull(watched(oldState));
    }

    @Test
    public void aLookUpWithNoContentsLetsTheGoneOnesGo() {
        ManualFillingState oldState = mCache.getStateFor(mOldContents);
        when(mOldContents.isDestroyed()).thenReturn(true);

        // As when no tab is shown (the tab switcher).
        mCache.getStateFor((WebContents) null);

        assertEquals(0, held().size());
        assertNull(watched(oldState));
    }

    @Test
    public void destroyingTheStateOfContentsAlreadyGoneDestroysIt() {
        ManualFillingState oldState = mCache.getStateFor(mOldContents);
        when(mOldContents.isDestroyed()).thenReturn(true);

        mCache.destroyStateFor(mOldContents);

        assertEquals(0, held().size());
        assertNull(watched(oldState));
    }

    @Test
    public void contentsStillThereKeepTheirState() {
        ManualFillingState state = mCache.getStateFor(mOldContents);

        mCache.getStateFor(mNewContents);

        assertSame(state, mCache.getStateFor(mOldContents));
        assertNotSame(state, mCache.getStateFor(mNewContents));
        assertEquals(2, held().size());
    }

    private static @Nullable WebContents watched(ManualFillingState state) {
        WebContentsObserver observer = state.getWebContentsObserverForTesting();
        return observer == null ? null : observer.getWebContents();
    }

    @SuppressWarnings("unchecked")
    private Map<WebContents, ManualFillingState> held() {
        try {
            Field field = ManualFillingStateCache.class.getDeclaredField("mStatesForWebContents");
            field.setAccessible(true);
            return (Map<WebContents, ManualFillingState>) field.get(mCache);
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
    }
}
