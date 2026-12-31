// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Matrix;

import androidx.annotation.VisibleForTesting;
import androidx.core.util.AtomicFile;

import org.chromium.base.Callback;
import org.chromium.base.ContextUtils;
import org.chromium.base.ThreadUtils;
import org.chromium.base.task.PostTask;
import org.chromium.base.task.SequencedTaskRunner;
import org.chromium.base.task.TaskTraits;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.browsing_data.BrowsingDataType;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;

/**
 * Home's page previews (docs/ux.md §10): a picture of each tab's page, as it was last seen, for
 * every window. The most recently used {@link #CAPACITY} are in memory; each is a small file too,
 * in the app's own storage and in no backup, so that a tab that isn't loaded (after a restart, in
 * another space) has its picture. Incognito tabs have none.
 *
 * <p>A tab is named by its sync id, which stays its own across restarts and space switches. Its
 * picture is of a page of one site, and is only shown for a page of that site: sync may have taken
 * a tab that isn't loaded elsewhere. A picture goes with its tab ({@link #keepOnly}), and with the
 * browsing data it shows: all of them as history, cache or site data is deleted, a site's as that
 * site's data or a page of it is (tab-previews-cleared.patch).
 *
 * <p>UI thread only; the files are used in order, one at a time, on a background sequence.
 */
@NullMarked
public final class TabPreviews {
    /** How many previews are kept in memory: a few screens of cards. */
    public static final int CAPACITY = 24;

    // A file's picture is no larger than covers a card (home's cards are half a phone wide and
    // AllTabsView.CARD_PREVIEW_DP high), which Chromium's captures of a phone's pages aren't, only
    // a tablet's; and it shows no more of a tall page than a card may.
    private static final int COVERS_WIDTH = 600;
    private static final int COVERS_HEIGHT = 500;
    private static final float TALLEST = 1.25f;
    private static final int JPEG_QUALITY = 80;

    private static final String DIR = "lb_tab_previews";
    private static final String SUFFIX = ".jpg";

    private static @Nullable TabPreviews sInstance;

    private record Preview(String site, Bitmap picture) {}

    private final LinkedHashMap<String, Preview> mMemory =
            new LinkedHashMap<>(CAPACITY, 0.75f, /* accessOrder= */ true) {
                @Override
                protected boolean removeEldestEntry(Map.Entry<String, Preview> eldest) {
                    return size() > CAPACITY;
                }
            };
    private final SequencedTaskRunner mFiles =
            PostTask.createSequencedTaskRunner(TaskTraits.USER_VISIBLE_MAY_BLOCK);

    /** The tabs the files were last checked against; null once one was written since. */
    private @Nullable Set<String> mFilesKeptFor;

    /** The sites whose pictures {@link #deleteSites} is about to delete. */
    private final Set<String> mSitesToDelete = new HashSet<>();

    /**
     * Counts the times pictures were deleted with browsing data, so that one read or asked for
     * before isn't shown or kept after.
     */
    private int mDeletions;

    private @Nullable Runnable mOnDeleted;

    @VisibleForTesting
    TabPreviews() {}

    /** The app's previews. */
    public static TabPreviews get() {
        ThreadUtils.assertOnUiThread();
        if (sInstance == null) sInstance = new TabPreviews();
        return sInstance;
    }

    /** As after a restart: nothing in memory, the files as they are. */
    public static void restartForTesting() {
        sInstance = null;
    }

    /** {@code onDeleted} runs once pictures were deleted with browsing data: home shows them. */
    public void setOnDeleted(Runnable onDeleted) {
        mOnDeleted = onDeleted;
    }

    /**
     * Keeps {@code picture}, of a page of {@code site} (its host; empty for a page without one), as
     * tab {@code tab}'s, in place of an older one.
     */
    public void put(String tab, String site, Bitmap picture) {
        if (tab.isEmpty()) return;
        mMemory.put(tab, new Preview(site, picture));
        mFilesKeptFor = null;
        mFiles.execute(() -> write(tab, site, picture));
    }

    /**
     * Gives {@code got} the picture of tab {@code tab}, which shows a page of {@code site}, or null
     * if there is none: at once from memory, else once the file is read.
     */
    public void load(String tab, String site, Callback<@Nullable Bitmap> got) {
        Preview known = mMemory.get(tab);
        if (tab.isEmpty() || known != null) {
            got.onResult(pictureOf(known, site));
            return;
        }
        int deletions = mDeletions;
        mFiles.execute(
                () -> {
                    File file = file(tab, site);
                    // Many tabs have none, and Android logs an error for each it can't open.
                    Bitmap saved =
                            file.isFile() ? BitmapFactory.decodeFile(file.getPath()) : null;
                    PostTask.postTask(
                            TaskTraits.UI_DEFAULT,
                            () -> {
                                boolean captured = mMemory.containsKey(tab);
                                if (!captured && saved != null && deletions == mDeletions) {
                                    mMemory.put(tab, new Preview(site, saved));
                                }
                                got.onResult(pictureOf(mMemory.get(tab), site));
                            });
                });
    }

    private static @Nullable Bitmap pictureOf(@Nullable Preview preview, String site) {
        return preview != null && preview.site.equals(site) ? preview.picture : null;
    }

    /**
     * How often pictures were deleted with browsing data: a picture asked for before the last
     * time, and only here after, isn't to be kept.
     */
    public int deletions() {
        return mDeletions;
    }

    /** Deletes the pictures of every tab but {@code tabs}: the others have closed. */
    public void keepOnly(Set<String> tabs) {
        mMemory.keySet().retainAll(tabs);
        if (tabs.equals(mFilesKeptFor)) return;
        Set<String> kept = new HashSet<>(tabs);
        mFilesKeptFor = kept;
        mFiles.execute(
                () -> {
                    Set<String> names = new HashSet<>();
                    for (String tab : kept) names.add(nameOf(tab));
                    deleteFiles(name -> !names.contains(tabIn(name)));
                });
    }

    /**
     * Browsing data of {@code types} (BrowsingDataType) is being deleted, whatever its time period:
     * the pictures show what was visited, and are taken again as the tabs are shown. Not when
     * Chromium itself deletes its cache, as it does when the phone's language changes.
     */
    public void onBrowsingDataDeleted(int[] types, boolean byUser) {
        if (!byUser) return;
        for (int type : types) {
            if (type == BrowsingDataType.HISTORY
                    || type == BrowsingDataType.CACHE
                    || type == BrowsingDataType.SITE_DATA) {
                deleteAll();
                return;
            }
        }
    }

    /** The data of the site with {@code host} is being deleted, in Site settings or the like. */
    public void onSiteDataDeleted(@Nullable String host) {
        if (host != null) deleteSites(List.of(TabNames.siteOf("https://" + host)));
    }

    /**
     * The pages with {@code urls} were deleted from history, here or on another synced device;
     * {@code allTime} with none: every page. {@code expired}: for their age, which history does by
     * itself, and which says nothing of a site's other pages.
     */
    public void onHistoryDeleted(String[] urls, boolean allTime, boolean expired) {
        if (expired) return;
        if (allTime && urls.length == 0) {
            deleteAll();
            return;
        }
        List<String> sites = new ArrayList<>(urls.length);
        for (String url : urls) sites.add(TabNames.siteOf(url));
        deleteSites(sites);
    }

    private void deleteAll() {
        mMemory.clear();
        mDeletions++;
        mFiles.execute(() -> deleteFiles(name -> true));
        if (mOnDeleted != null) mOnDeleted.run();
    }

    /** Deletes the pictures of {@code sites}, at once for all that are deleted together. */
    private void deleteSites(List<String> sites) {
        boolean due = !mSitesToDelete.isEmpty();
        mSitesToDelete.addAll(sites);
        if (due || mSitesToDelete.isEmpty()) return;
        PostTask.postTask(
                TaskTraits.UI_DEFAULT,
                () -> {
                    Set<String> deleted = new HashSet<>(mSitesToDelete);
                    mSitesToDelete.clear();
                    mMemory.values().removeIf(preview -> deleted.contains(preview.site));
                    mDeletions++;
                    mFiles.execute(
                            () -> {
                                Set<String> names = new HashSet<>();
                                for (String site : deleted) names.add(nameOf(site));
                                deleteFiles(name -> names.contains(siteIn(name)));
                            });
                    if (mOnDeleted != null) mOnDeleted.run();
                });
    }

    // ------------------------------------------------------------------ files, in the background

    /**
     * {@code page} as it is saved: a card shows the top of a page, across its whole width, so no
     * more of it than that and no larger than it shows it.
     */
    @VisibleForTesting
    static Bitmap shrink(Bitmap page) {
        int width = page.getWidth();
        int height = Math.min(page.getHeight(), Math.max(1, Math.round(width * TALLEST)));
        float covers = Math.max((float) COVERS_WIDTH / width, (float) COVERS_HEIGHT / height);
        float scale = Math.min(1f, covers);
        Matrix matrix = new Matrix();
        matrix.setScale(scale, scale);
        return Bitmap.createBitmap(page, 0, 0, width, height, matrix, /* filter= */ true);
    }

    private static void write(String tab, String site, Bitmap picture) {
        File file = file(tab, site);
        File dir = file.getParentFile();
        if (dir == null || !(dir.isDirectory() || dir.mkdirs())) return;
        // Whole or not at all: the app may end at any time.
        AtomicFile whole = new AtomicFile(file);
        boolean written = false;
        try {
            FileOutputStream out = whole.startWrite();
            written = shrink(picture).compress(Bitmap.CompressFormat.JPEG, JPEG_QUALITY, out);
            if (written) {
                whole.finishWrite(out);
            } else {
                // No room left: the picture is in memory, for as long as the app runs.
                whole.failWrite(out);
            }
        } catch (IOException e) {
            // Nor can a file be made.
        }
        // The tab's older picture, of another site or that couldn't be replaced, is out of date.
        String name = nameOf(tab);
        String current = written ? file.getName() : "";
        deleteFiles(other -> tabIn(other).equals(name) && !other.equals(current));
    }

    private static void deleteFiles(java.util.function.Predicate<String> which) {
        File[] files = dir().listFiles((dir, name) -> which.test(name));
        if (files == null) return;
        for (File file : files) file.delete();
    }

    private static File dir() {
        return new File(ContextUtils.getApplicationContext().getNoBackupFilesDir(), DIR);
    }

    private static File file(String tab, String site) {
        return new File(dir(), nameOf(tab) + "-" + nameOf(site) + SUFFIX);
    }

    /** The tab's part of file name {@code name}, as {@link #nameOf} makes it. */
    private static String tabIn(String name) {
        int end = name.indexOf('-');
        return end < 0 ? "" : name.substring(0, end);
    }

    /** The site's part of file name {@code name}, as {@link #nameOf} makes it. */
    private static String siteIn(String name) {
        // Also of a file the app ended in the middle of writing, which has an ending more.
        int start = name.indexOf('-');
        int end = name.indexOf('.', start + 1);
        return start < 0 || end < 0 ? "" : name.substring(start + 1, end);
    }

    /** {@code key}, which another device may have made up, as a part of a file name. */
    private static String nameOf(String key) {
        try {
            byte[] hash =
                    MessageDigest.getInstance("SHA-256")
                            .digest(key.getBytes(StandardCharsets.UTF_8));
            return String.format(Locale.ROOT, "%064x", new BigInteger(1, hash));
        } catch (NoSuchAlgorithmException e) {
            // Every Android has it.
            throw new AssertionError(e);
        }
    }
}
