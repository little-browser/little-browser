// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertTrue;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;

import java.time.Duration;
import java.util.Locale;

/** What the incognito tabs' notification says, and where swiping it away closes them. */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 34)
public class IncognitoNoticeTest {
    // The languages with our words (res/values-*/strings.xml): the website's, and Portugal's.
    private static final String[] OURS = {
        "en", "be", "de", "el", "es", "fr", "hi", "ja", "pt-rBR", "pt-rPT", "ru", "uk", "vi",
        "zh-rCN"
    };

    private static IncognitoNotice in(String language) {
        RuntimeEnvironment.setQualifiers(language);
        return IncognitoNotice.of(ContextUtils.getApplicationContext());
    }

    @Test
    public void itAsksAndSaysHow() {
        IncognitoNotice notice = in("en-rGB");
        assertEquals("Close incognito tabs?", notice.title());
        assertEquals(
                "Tap or swipe this notification to close all incognito tabs.", notice.text());
        assertTrue(notice.swipeCloses());
    }

    // Before Android 14 it can't be swiped away.
    @Test
    @Config(sdk = 33)
    public void beforeAndroid14ItSaysNothingOfASwipe() {
        IncognitoNotice notice = in("en");
        assertEquals("Tap this notification to close all incognito tabs.", notice.text());
        assertFalse(notice.swipeCloses());
    }

    // Each language with our words has all of them, its own.
    @Test
    public void everyLanguageOfOursSpeaksOfTheSwipe() {
        String english = in("en").text();
        for (String language : OURS) {
            IncognitoNotice notice = in(language);
            assertTrue(language, notice.swipeCloses());
            if (!language.equals("en")) assertNotEquals(language, english, notice.text());
            String asks = notice.title().toLowerCase(Locale.ROOT);
            assertTrue(language, asks.matches("(?s).*[?？;]$"));
        }
    }

    // Portugal's and Brazil's differ, as Chromium's do.
    @Test
    public void portugalHasItsOwnWords() {
        assertEquals("Fechar os separadores de navegação anónima?", in("pt-rPT").title());
        assertEquals("Fechar as guias anônimas?", in("pt-rBR").title());
    }

    // A language without ours has Chromium's words, which speak of no swipe: it closes nothing.
    @Test
    public void whereTheWordsSayNothingOfASwipeItClosesNothing() {
        for (String language : new String[] {"it", "pl", "ko", "zh-rTW"}) {
            IncognitoNotice notice = in(language);
            assertFalse(language, notice.swipeCloses());
            assertFalse(language, notice.text().isEmpty());
        }
    }

    // Android takes one that says no time away after three days, as a swipe does.
    @Test
    public void itStaysAsLongAsTheTabs() {
        assertTrue(IncognitoNotice.STAYS_MS > Duration.ofDays(365).toMillis());
    }
}
