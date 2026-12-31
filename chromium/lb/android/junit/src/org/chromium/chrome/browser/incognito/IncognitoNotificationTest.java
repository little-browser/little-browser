// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.incognito;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.verify;

import android.app.Notification;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowNotificationManager;

import org.chromium.base.ActivityState;
import org.chromium.base.ApplicationStatus;
import org.chromium.base.ContextUtils;
import org.chromium.base.UnownedUserDataHost;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.R;
import org.chromium.chrome.browser.ChromeTabbedActivity;
import org.chromium.chrome.browser.app.notifications.ContextualNotificationPermissionRequesterImpl;
import org.chromium.chrome.browser.notifications.permissions.NotificationPermissionController;
import org.chromium.chrome.browser.tabmodel.IncognitoTabHost;
import org.chromium.chrome.browser.tabmodel.IncognitoTabHostRegistry;
import org.chromium.chrome.browser.tabmodel.IncognitoTabModelObserver;
import org.chromium.chrome.browser.tabmodel.TabModelSelector;
import org.chromium.ui.base.ActivityWindowAndroid;

import java.util.ArrayList;
import java.util.List;

/**
 * The first incognito tab asks for notifications in context, and its notification shows once they
 * are allowed (android/patches/contextual-notification-permission.patch). It asks to close every
 * incognito tab, which a tap and a swipe do (android/patches/incognito-notification-swipe.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class IncognitoNotificationTest {
    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();
    @Mock private ChromeTabbedActivity mActivity;
    @Mock private ActivityWindowAndroid mWindow;
    @Mock private NotificationPermissionController mPermission;
    @Mock private TabModelSelector mSelector;
    @Mock private IncognitoTabHost mHost;

    private final UnownedUserDataHost mUserData = new UnownedUserDataHost();
    private final List<IncognitoTabModelObserver> mObservers = new ArrayList<>();
    private NotificationManager mManager;
    private ShadowNotificationManager mNotifications;

    @Before
    public void setUp() {
        doReturn(mWindow).when(mActivity).getWindowAndroid();
        doReturn(mUserData).when(mWindow).getUnownedUserDataHost();
        NotificationPermissionController.attach(mWindow, mPermission);
        ContextualNotificationPermissionRequesterImpl.initialize();
        ApplicationStatus.onStateChangeForTesting(mActivity, ActivityState.CREATED);
        ApplicationStatus.onStateChangeForTesting(mActivity, ActivityState.STARTED);
        ApplicationStatus.onStateChangeForTesting(mActivity, ActivityState.RESUMED);
        doAnswer(i -> mObservers.add(i.getArgument(0)))
                .when(mSelector)
                .addIncognitoTabModelObserver(any());
        IncognitoNotificationPresenceController.observeTabModelSelector(mSelector);
        IncognitoTabHostRegistry.getInstance().register(mHost);
        mManager =
                (NotificationManager)
                        ContextUtils.getApplicationContext()
                                .getSystemService(Context.NOTIFICATION_SERVICE);
        mNotifications = Shadows.shadowOf(mManager);
    }

    @After
    public void tearDown() {
        IncognitoTabHostRegistry.getInstance().clearForTesting();
        NotificationPermissionController.detach(mPermission);
        ApplicationStatus.onStateChangeForTesting(mActivity, ActivityState.PAUSED);
        ApplicationStatus.onStateChangeForTesting(mActivity, ActivityState.STOPPED);
        ApplicationStatus.onStateChangeForTesting(mActivity, ActivityState.DESTROYED);
    }

    private void firstTab() {
        doReturn(true).when(mHost).hasIncognitoTabs();
        mObservers.get(0).wasFirstTabCreated();
    }

    private void lastTabClosed() {
        doReturn(false).when(mHost).hasIncognitoTabs();
        mObservers.get(0).didBecomeEmpty();
    }

    /** The app goes behind Android's question, or its settings, and comes back. */
    private void backFromAndroid() {
        ApplicationStatus.onStateChangeForTesting(mActivity, ActivityState.PAUSED);
        ApplicationStatus.onStateChangeForTesting(mActivity, ActivityState.RESUMED);
    }

    private int incognitoNotifications() {
        int count = 0;
        for (var n : mNotifications.getActiveNotifications()) {
            if (IncognitoNotificationManager.INCOGNITO_TABS_OPEN_TAG.equals(n.getTag())) count++;
        }
        return count;
    }

    // With no field trial, as this build has none, the first incognito tab asks in context.
    @Test
    public void theFirstIncognitoTabAsksForNotifications() {
        mNotifications.setNotificationsEnabled(false);
        firstTab();
        verify(mPermission).requestPermissionIfNeeded(true);
    }

    // Allowed already: the notification shows with the first incognito tab, and goes with the
    // last.
    @Test
    public void theNotificationShowsWithTheFirstTab() {
        mNotifications.setNotificationsEnabled(true);
        firstTab();
        assertEquals(1, incognitoNotifications());
        lastTabClosed();
        assertEquals(0, incognitoNotifications());
    }

    // Not allowed yet: Android drops the notification Chromium shows with the first tab; once the
    // question is answered yes, it shows when the app is back.
    @Test
    public void theNotificationShowsOnceAllowed() {
        mNotifications.setNotificationsEnabled(false);
        firstTab();
        mManager.cancelAll();
        backFromAndroid();
        assertEquals(0, incognitoNotifications());
        mNotifications.setNotificationsEnabled(true);
        backFromAndroid();
        assertEquals(1, incognitoNotifications());
        // Shown once: a later return doesn't show it again after it is gone.
        mManager.cancelAll();
        backFromAndroid();
        assertEquals(0, incognitoNotifications());
    }

    private Notification notification() {
        for (var n : mNotifications.getActiveNotifications()) {
            if (IncognitoNotificationManager.INCOGNITO_TABS_OPEN_TAG.equals(n.getTag())) {
                return n.getNotification();
            }
        }
        throw new AssertionError("no incognito notification");
    }

    /** The intent that {@code pending}, through Chromium's receiver, passes on. */
    private static Intent passesOn(PendingIntent pending) {
        Intent wrapper = Shadows.shadowOf(pending).getSavedIntent();
        PendingIntent inner =
                wrapper.getParcelableExtra(
                        "notifications.NotificationIntentInterceptor.EXTRA_PENDING_INTENT");
        return Shadows.shadowOf(inner).getSavedIntent();
    }

    // Swiped away, it closes the incognito tabs as a tap does (incognito-notification-swipe.patch);
    // it stays when the notifications are cleared all at once.
    @Test
    public void aSwipeClosesTheTabsAsATapDoes() {
        mNotifications.setNotificationsEnabled(true);
        firstTab();
        Notification shown = notification();
        Intent tapped = passesOn(shown.contentIntent);
        assertEquals(
                "com.google.android.apps.chrome.incognito.CLOSE_ALL_INCOGNITO", tapped.getAction());
        Intent swiped = passesOn(shown.deleteIntent);
        assertEquals(tapped.getAction(), swiped.getAction());
        assertEquals(tapped.getComponent(), swiped.getComponent());
        assertTrue(Shadows.shadowOf(shown.deleteIntent).isBroadcastIntent());
        assertTrue((shown.flags & Notification.FLAG_ONGOING_EVENT) != 0);
    }

    private void assertAsks(String title, String text) {
        mNotifications.setNotificationsEnabled(true);
        firstTab();
        Bundle extras = notification().extras;
        assertEquals(title, String.valueOf(extras.getCharSequence(Notification.EXTRA_TITLE)));
        assertEquals(text, String.valueOf(extras.getCharSequence(Notification.EXTRA_TEXT)));
    }

    // It asks to close them, and says how.
    @Test
    @Config(sdk = 34)
    public void itAsksToCloseTheTabs() {
        assertAsks(
                "Close incognito tabs?",
                "Tap or swipe this notification to close all incognito tabs.");
    }

    // Before Android 14 it can't be swiped away.
    @Test
    @Config(sdk = 33)
    public void itSaysOnlyWhatWorks() {
        assertAsks("Close incognito tabs?", "Tap this notification to close all incognito tabs.");
    }

    @Test
    @Config(sdk = 34, qualifiers = "es")
    public void itAsksInThePhonesLanguage() {
        assertAsks(
                "¿Cerrar las pestañas de incógnito?",
                "Toca o desliza esta notificación para cerrar todas las pestañas de incógnito.");
    }

    // A language ours aren't in has Chromium's words, not English.
    @Test
    @Config(sdk = 34, qualifiers = "it")
    public void anotherLanguageHasChromiumsWords() {
        Context context = ContextUtils.getApplicationContext();
        String title = context.getString(R.string.close_all_incognito_notification_title);
        assertNotEquals("Incognito Tabs", title);
        assertAsks(title, context.getString(R.string.close_all_incognito_notification));
    }

    // The incognito tabs closed before notifications were allowed: nothing to show.
    @Test
    public void nothingShowsOnceTheIncognitoTabsAreGone() {
        mNotifications.setNotificationsEnabled(false);
        firstTab();
        mManager.cancelAll();
        lastTabClosed();
        mNotifications.setNotificationsEnabled(true);
        backFromAndroid();
        assertEquals(0, incognitoNotifications());
    }
}
