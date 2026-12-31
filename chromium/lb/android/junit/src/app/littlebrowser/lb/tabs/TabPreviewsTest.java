// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.graphics.Bitmap;
import android.graphics.Color;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.annotation.GraphicsMode;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.base.test.RobolectricUtil;
import org.chromium.chrome.browser.browsing_data.BrowsingDataType;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;

/** A tab's picture outlives a restart, is shown for its tab and site only, and goes with them. */
@RunWith(BaseRobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class TabPreviewsTest {
    private static final String SITE = "news.example";

    private TabPreviews mPreviews;

    @Before
    public void setUp() {
        mPreviews = new TabPreviews();
    }

    private static Bitmap picture(int color) {
        Bitmap bitmap = Bitmap.createBitmap(540, 600, Bitmap.Config.ARGB_8888);
        bitmap.eraseColor(color);
        return bitmap;
    }

    private Bitmap load(String tab, String site) {
        List<Bitmap> got = new ArrayList<>();
        mPreviews.load(tab, site, got::add);
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(1, got.size());
        return got.get(0);
    }

    /** As after a restart: nothing in memory. */
    private void restart() {
        RobolectricUtil.runAllBackgroundAndUi();
        mPreviews = new TabPreviews();
    }

    private static File dir() {
        return new File(
                ContextUtils.getApplicationContext().getNoBackupFilesDir(), "lb_tab_previews");
    }

    private static List<File> files() {
        RobolectricUtil.runAllBackgroundAndUi();
        File[] files = dir().listFiles();
        return files == null ? List.of() : List.of(files);
    }

    private static void assertColor(int expected, Bitmap bitmap) {
        assertNotNull(bitmap);
        int got = bitmap.getPixel(bitmap.getWidth() / 2, bitmap.getHeight() / 2);
        // A JPEG's colours are near.
        assertEquals(Color.red(expected), Color.red(got), 8);
        assertEquals(Color.green(expected), Color.green(got), 8);
        assertEquals(Color.blue(expected), Color.blue(got), 8);
    }

    // In memory at once, for the card drawn as it was taken; a newer one takes its place.
    @Test
    public void aPictureIsThereAtOnce() {
        Bitmap first = picture(Color.RED);
        mPreviews.put("t1", SITE, first);
        List<Bitmap> got = new ArrayList<>();
        mPreviews.load("t1", SITE, got::add);
        assertSame(first, got.get(0));
        Bitmap newer = picture(Color.BLUE);
        mPreviews.put("t1", SITE, newer);
        mPreviews.load("t1", SITE, got::add);
        assertSame(newer, got.get(1));
        assertNull(load("t2", SITE));
    }

    // After a restart each tab still has its own, the last one taken.
    @Test
    public void picturesOutliveARestart() {
        mPreviews.put("t1", SITE, picture(Color.RED));
        mPreviews.put("t2", "b.example", picture(Color.GREEN));
        mPreviews.put("t1", SITE, picture(Color.BLUE));
        restart();
        assertColor(Color.BLUE, load("t1", SITE));
        assertColor(Color.GREEN, load("t2", "b.example"));
        assertNull(load("t3", SITE));
        assertEquals(2, files().size());
        // Read once: it is in memory now.
        for (File file : files()) assertTrue(file.delete());
        assertColor(Color.BLUE, load("t1", SITE));
    }

    // In no backup, and a tab's id, which another device may have made, names no other place.
    @Test
    public void filesStayInTheirFolder() {
        mPreviews.put("../../shared_prefs/x", "a/../b", picture(Color.RED));
        assertEquals(1, files().size());
        assertTrue(files().get(0).getName().matches("[0-9a-f]{64}-[0-9a-f]{64}\\.jpg"));
        restart();
        assertColor(Color.RED, load("../../shared_prefs/x", "a/../b"));
    }

    // Another device took the tab to another site: its old page's picture isn't the new one's. Once
    // it is shown here, only the new picture is kept.
    @Test
    public void aPictureIsOnlyForItsSite() {
        mPreviews.put("t1", SITE, picture(Color.RED));
        assertNull(load("t1", "bank.example"));
        restart();
        assertNull(load("t1", "bank.example"));
        assertColor(Color.RED, load("t1", SITE));
        mPreviews.put("t1", "bank.example", picture(Color.GREEN));
        assertEquals(1, files().size());
        restart();
        assertNull(load("t1", SITE));
        assertColor(Color.GREEN, load("t1", "bank.example"));
    }

    // A blank tab has no id, and no picture; it doesn't take the last one without an id either.
    @Test
    public void aTabWithoutAnIdHasNone() {
        mPreviews.put("", SITE, picture(Color.RED));
        assertNull(load("", SITE));
        assertTrue(files().isEmpty());
    }

    // The tabs that closed lose theirs, in memory and on the device, with whatever a write the app
    // ended in left; the others keep theirs.
    @Test
    public void aClosedTabsPictureGoes() throws IOException {
        mPreviews.put("t1", SITE, picture(Color.RED));
        File left = new File(dir(), files().get(0).getName() + ".new");
        assertTrue(left.createNewFile());
        mPreviews.put("t2", SITE, picture(Color.GREEN));
        File other = new File(dir(), "leftover");
        assertTrue(other.createNewFile());
        mPreviews.keepOnly(Set.of("t2", "t3"));
        assertNull(load("t1", SITE));
        assertNotNull(load("t2", SITE));
        assertFalse(left.exists());
        assertFalse(other.exists());
        restart();
        assertNull(load("t1", SITE));
        assertColor(Color.GREEN, load("t2", SITE));
    }

    // Kept for the same tabs again, the files needn't be looked through, unless one was written.
    @Test
    public void aLatePictureOfAClosedTabGoesNextTime() {
        mPreviews.put("t1", SITE, picture(Color.RED));
        mPreviews.keepOnly(Set.of("t1"));
        assertEquals(1, files().size());
        mPreviews.put("closed", SITE, picture(Color.GREEN));
        mPreviews.keepOnly(Set.of("t1"));
        assertEquals(1, files().size());
        assertNull(load("closed", SITE));
    }

    // Browsing data deleted: every picture goes, one being read too, and home is told.
    @Test
    public void deletingBrowsingDataDeletesThemAll() {
        mPreviews.put("t1", SITE, picture(Color.RED));
        mPreviews.put("t2", SITE, picture(Color.GREEN));
        restart();
        int[] told = {0};
        mPreviews.setOnDeleted(() -> told[0]++);
        assertNotNull(load("t2", SITE));
        List<Bitmap> got = new ArrayList<>();
        mPreviews.load("t1", SITE, got::add);
        int before = mPreviews.deletions();
        mPreviews.onBrowsingDataDeleted(new int[] {BrowsingDataType.HISTORY}, /* byUser= */ true);
        assertEquals(1, told[0]);
        assertNotEquals(before, mPreviews.deletions());
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(1, got.size());
        assertNull(got.get(0));
        assertNull(load("t1", SITE));
        assertNull(load("t2", SITE));
        assertTrue(files().isEmpty());
    }

    // What shows where someone was takes them along: history, cached images, site data. Nothing
    // else does, nor Chromium's own clearing of its cache (the phone's language changed).
    @Test
    public void whichBrowsingDataTakesThemAlong() {
        int[] takes = {BrowsingDataType.HISTORY, BrowsingDataType.CACHE, BrowsingDataType.SITE_DATA};
        for (int type : takes) {
            mPreviews.put("t1", SITE, picture(Color.RED));
            mPreviews.onBrowsingDataDeleted(new int[] {type}, /* byUser= */ false);
            mPreviews.onBrowsingDataDeleted(
                    new int[] {BrowsingDataType.FORM_DATA, BrowsingDataType.SITE_SETTINGS},
                    /* byUser= */ true);
            assertNotNull(load("t1", SITE));
            assertEquals(1, files().size());
            mPreviews.onBrowsingDataDeleted(
                    new int[] {BrowsingDataType.FORM_DATA, type}, /* byUser= */ true);
            assertNull(load("t1", SITE));
            assertTrue(files().isEmpty());
        }
    }

    // A site's data deleted: its pictures go, in memory and on the device, one being read too, and
    // no other site's. Many sites deleted together redraw home once.
    @Test
    public void deletingASitesDataDeletesItsPictures() throws IOException {
        mPreviews.put("t1", SITE, picture(Color.RED));
        mPreviews.put("t2", "other.example", picture(Color.GREEN));
        mPreviews.put("t3", SITE, picture(Color.RED));
        restart();
        int[] told = {0};
        mPreviews.setOnDeleted(() -> told[0]++);
        for (File file : files()) assertTrue(new File(file.getPath() + ".new").createNewFile());
        assertNotNull(load("t3", SITE));
        List<Bitmap> got = new ArrayList<>();
        mPreviews.load("t1", SITE, got::add);
        mPreviews.onSiteDataDeleted("www." + SITE);
        mPreviews.onSiteDataDeleted("third.example");
        mPreviews.onSiteDataDeleted(null);
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(1, told[0]);
        assertNull(load("t1", SITE));
        assertNull(load("t3", SITE));
        // The other site's, and what a write the app ended in left of it.
        assertEquals(2, files().size());
        restart();
        assertNull(load("t1", SITE));
        assertColor(Color.GREEN, load("t2", "other.example"));
    }

    // Pages deleted from history take the pictures of their sites along, and all of history every
    // picture; pages history drops for their age, none.
    @Test
    public void deletingPagesFromHistoryDeletesTheirSitesPictures() {
        mPreviews.put("t1", SITE, picture(Color.RED));
        mPreviews.put("t2", "other.example", picture(Color.GREEN));
        String[] page = {"https://" + SITE + "/a?b"};
        mPreviews.onHistoryDeleted(page, /* allTime= */ false, /* expired= */ true);
        RobolectricUtil.runAllBackgroundAndUi();
        assertNotNull(load("t1", SITE));
        mPreviews.onHistoryDeleted(new String[0], /* allTime= */ false, /* expired= */ false);
        RobolectricUtil.runAllBackgroundAndUi();
        assertNotNull(load("t1", SITE));
        mPreviews.onHistoryDeleted(page, /* allTime= */ true, /* expired= */ false);
        RobolectricUtil.runAllBackgroundAndUi();
        assertNull(load("t1", SITE));
        assertNotNull(load("t2", "other.example"));
        mPreviews.onHistoryDeleted(new String[0], /* allTime= */ true, /* expired= */ false);
        assertNull(load("t2", "other.example"));
        assertTrue(files().isEmpty());
    }

    // One taken while the file was read is newer.
    @Test
    public void aPictureTakenWhileTheOldOneIsReadIsShown() {
        mPreviews.put("t1", SITE, picture(Color.RED));
        restart();
        List<Bitmap> got = new ArrayList<>();
        mPreviews.load("t1", SITE, got::add);
        Bitmap newer = picture(Color.BLUE);
        mPreviews.put("t1", SITE, newer);
        RobolectricUtil.runAllBackgroundAndUi();
        assertSame(newer, got.get(0));
        assertSame(newer, load("t1", SITE));
    }

    // A file that isn't a picture (the storage was damaged) is no picture.
    @Test
    public void aDamagedFileIsNoPicture() throws IOException {
        mPreviews.put("t1", SITE, picture(Color.RED));
        Files.write(files().get(0).toPath(), new byte[] {1, 2, 3});
        restart();
        assertNull(load("t1", SITE));
    }

    // Nowhere to write (no room, a file in the way): the picture is in memory all the same.
    @Test
    public void withoutRoomThePictureIsInMemory() throws IOException {
        assertTrue(dir().createNewFile());
        Bitmap red = picture(Color.RED);
        mPreviews.put("t1", SITE, red);
        RobolectricUtil.runAllBackgroundAndUi();
        assertSame(red, load("t1", SITE));
        assertTrue(dir().isFile());
    }

    // Memory holds a few screens of cards, the least recently used going first; those are read
    // again from their files.
    @Test
    public void theLeastRecentlyUsedLeaveMemory() {
        Bitmap[] taken = new Bitmap[TabPreviews.CAPACITY + 1];
        for (int i = 0; i < TabPreviews.CAPACITY; i++) {
            taken[i] = picture(Color.RED);
            mPreviews.put("t" + i, SITE, taken[i]);
        }
        // Looking at t0 makes it recent, so t1 is the oldest when one more comes.
        assertSame(taken[0], load("t0", SITE));
        mPreviews.put("more", SITE, picture(Color.GREEN));
        assertSame(taken[0], load("t0", SITE));
        Bitmap again = load("t1", SITE);
        assertTrue(again != taken[1]);
        assertColor(Color.RED, again);
    }

    // A file holds what a card shows, no larger: the top of a tall page, and a page captured wide
    // still as high as a card.
    @Test
    public void aFileHoldsWhatACardShows() {
        assertSize(540, 675, TabPreviews.shrink(sized(540, 1200)));
        assertSize(540, 600, TabPreviews.shrink(sized(540, 600)));
        assertSize(600, 750, TabPreviews.shrink(sized(1200, 2600)));
        assertSize(1071, 430, TabPreviews.shrink(sized(1071, 430)));
        assertSize(1000, 500, TabPreviews.shrink(sized(2000, 1000)));
        assertSize(1, 1, TabPreviews.shrink(sized(1, 9)));
        // The top is what is kept.
        Bitmap page = sized(540, 1200);
        page.eraseColor(Color.RED);
        for (int y = 700; y < 1200; y++) {
            for (int x = 0; x < 540; x += 90) page.setPixel(x, y, Color.BLUE);
        }
        Bitmap kept = TabPreviews.shrink(page);
        for (int y = 0; y < kept.getHeight(); y++) assertEquals(Color.RED, kept.getPixel(0, y));
    }

    private static Bitmap sized(int width, int height) {
        return Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
    }

    private static void assertSize(int width, int height, Bitmap bitmap) {
        assertEquals(width + "x" + height, bitmap.getWidth() + "x" + bitmap.getHeight());
    }
}
