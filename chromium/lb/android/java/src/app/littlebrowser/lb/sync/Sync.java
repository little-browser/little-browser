// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.sync;

import android.app.Activity;

import org.jni_zero.CalledByNative;
import org.jni_zero.JNINamespace;
import org.jni_zero.JniType;
import org.jni_zero.NativeMethods;

import org.chromium.base.Callback;
import org.chromium.base.ObserverList;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import java.util.ArrayList;
import java.util.List;

/**
 * Sync (docs/design.md §8) from Java: the shared sync service (lb/browser/sync/sync_service.h),
 * browser-wide like on the desktop. lb-core decides everything; this hands Settings → Sync its
 * state and devices and passes on what the user does. UI thread only.
 */
@NullMarked
@JNINamespace("lb")
public final class Sync {
    /** Sync's state, as the service's {@code SyncState}. */
    public static final int OFF = 0;
    public static final int LOADING = 1;
    public static final int ON = 2;
    /** Another device removed this one: sync stopped, and the data stays. */
    public static final int REMOVED = 3;
    /**
     * Its group is gone from the sync store and this device hadn't reached it for over a year:
     * sync stopped, and the data stays.
     */
    public static final int GROUP_GONE = 4;

    /** Whether sync stopped here without this device turning it off (lb::SyncStopped). */
    public static boolean stopped(int state) {
        return state == REMOVED || state == GROUP_GONE;
    }

    /**
     * Settings → Sync's status card (lb-core's sync::status, through the shared
     * SyncStatusCard): its look, ...
     */
    public static final int LOOK_UP_TO_DATE = 0;
    public static final int LOOK_SYNCING = 1;
    public static final int LOOK_PROBLEM = 2;

    /** ... the line under its headline, ... */
    public static final int LINE_LAST_SYNCED = 0;
    public static final int LINE_NOT_SYNCED_YET = 1;
    public static final int LINE_CONNECTING = 2;
    public static final int LINE_RECEIVING = 3;
    public static final int LINE_SENDING = 4;
    public static final int LINE_FINISHING = 5;
    public static final int LINE_UNREACHABLE = 6;
    public static final int LINE_FULL = 7;

    /** ... and its bar: a fill in percent, or none, or one that moves. */
    public static final int BAR_NONE = -1;
    public static final int BAR_MOVING = -2;

    /** What the status card shows (see the LOOK_, LINE_ and BAR_ numbers). */
    public static final class Status {
        public final int look;
        public final int line;
        public final int percent;
        /** The first sync since joining, restoring or turning on: browsing can go on. */
        public final boolean first;
        /** While receiving: the files read, of how many. */
        public final int done;
        public final int total;

        public Status(int look, int line, int percent, boolean first, int done, int total) {
            this.look = look;
            this.line = line;
            this.percent = percent;
            this.first = first;
            this.done = done;
            this.total = total;
        }
    }

    /**
     * How joining a group, or adding a device, ended, as the service's {@code SyncJoinResult}.
     */
    public static final int JOINED = 0;
    public static final int NOT_A_CODE = 1;
    public static final int EXPIRED = 2;
    public static final int UNREACHABLE = 3;
    public static final int REFUSED = 4;
    /** The device this one let in is in the group. */
    public static final int ADDED = 5;
    /** A typed code that no device shows, or not the one it shows. */
    public static final int WRONG_CODE = 7;
    /** The device to let in has a version that can't sync with this group's. */
    public static final int OUTDATED = 8;

    /**
     * The kinds of data this device syncs or not, as the service's {@code SyncData}
     * (lb/browser/sync/sync_data.h): each on until turned off. Profiles always sync. The
     * extensions list (6) is desktop only.
     */
    public static final int DATA_BOOKMARKS = 0;

    /** Spaces, their pinned tabs and pinned groups. */
    public static final int DATA_SPACES = 1;

    /** Today tabs and today groups, and the archive. */
    public static final int DATA_OPEN_TABS = 2;
    public static final int DATA_SETTINGS = 3;

    /** Autofill addresses. */
    public static final int DATA_ADDRESSES = 4;

    /** History, the last 30 days. */
    public static final int DATA_HISTORY = 5;

    public static final int[] DATA = {
        DATA_BOOKMARKS, DATA_SPACES, DATA_OPEN_TABS, DATA_SETTINGS, DATA_ADDRESSES, DATA_HISTORY
    };

    /** A device of the group. */
    public static final class Device {
        public final String id;
        public final String name;
        /** "macos", "linux", "windows" or "android". */
        public final String platform;
        public final boolean thisDevice;
        /** When it last synced, in milliseconds since the Unix epoch; -1 for never. */
        public final long lastSynced;
        /** It hasn't synced for 90 days. */
        public final boolean inactive;
        /** Its clock runs more than a day ahead of this device's. */
        public final boolean wrongClock;
        /**
         * Where and when it was added, "Added on Pixel 9, 24 December 2026"; "" when its record
         * doesn't say.
         */
        public final String added;

        public Device(
                String id,
                String name,
                String platform,
                boolean thisDevice,
                long lastSynced,
                boolean inactive,
                boolean wrongClock,
                String added) {
            this.id = id;
            this.name = name;
            this.platform = platform;
            this.thisDevice = thisDevice;
            this.lastSynced = lastSynced;
            this.inactive = inactive;
            this.wrongClock = wrongClock;
            this.added = added;
        }
    }

    private static final ObserverList<Runnable> sObservers = new ObserverList<>();
    private static final ObserverList<Runnable> sProgressObservers = new ObserverList<>();
    private static boolean sObserving;

    private Sync() {}

    public static int state() {
        return SyncJni.get().state();
    }

    /**
     * Whether this device has data of its own (more profiles or spaces than a new browser,
     * bookmarks, pinned tabs, an archive), so joining a group asks what happens to it.
     */
    public static boolean asksAboutOwnData() {
        return SyncJni.get().asksAboutOwnData();
    }

    /**
     * The answer, for the next join that succeeds: replace this device's copy with the group's
     * ({@code true}), or keep it and add it to the group ({@code false}).
     */
    public static void setReplaceOnJoin(boolean replace) {
        SyncJni.get().setReplaceOnJoin(replace);
    }

    /** Whether this device syncs {@code data} (one of {@link #DATA}). */
    public static boolean syncs(int data) {
        return SyncJni.get().syncs(data);
    }

    /** Turns syncing {@code data} on or off on this device. */
    public static void setSyncs(int data, boolean on) {
        SyncJni.get().setSyncs(data, on);
    }

    /** What the status card shows now: the running check's progress, or how the last ended. */
    public static Status status() {
        int[] s = SyncJni.get().status();
        return new Status(s[0], s[1], s[2], s[3] != 0, s[4], s[5]);
    }

    /**
     * Calls {@code progress} at each step of a running check, for the status card: the page
     * itself isn't drawn again.
     */
    public static void addProgressObserver(Runnable progress) {
        if (!sObserving) {
            sObserving = true;
            SyncJni.get().observe();
        }
        sProgressObservers.addObserver(progress);
    }

    public static void removeProgressObserver(Runnable progress) {
        sProgressObservers.removeObserver(progress);
    }

    @CalledByNative
    static void onProgress() {
        for (Runnable progress : sProgressObservers) progress.run();
    }

    /** A step of a check, as the native side tells of one. */
    public static void notifyProgressForTesting() {
        onProgress();
    }

    /** When this device last synced, in milliseconds since the epoch; -1 before it did. */
    public static long lastSynced() {
        return SyncJni.get().lastSynced();
    }

    /** Calls {@code changed} whenever the state, the devices or the records change. */
    public static void addObserver(Runnable changed) {
        if (!sObserving) {
            sObserving = true;
            SyncJni.get().observe();
        }
        sObservers.addObserver(changed);
    }

    public static void removeObserver(Runnable changed) {
        sObservers.removeObserver(changed);
    }

    @CalledByNative
    static void onChanged() {
        notifyObservers();
    }

    /**
     * Calls every observer, as a change does: for what ends outside the service's state, such as
     * a join, so whichever page shows then hears of it.
     */
    public static void notifyObservers() {
        for (Runnable changed : sObservers) changed.run();
    }

    /** Forgets the observers, and that the native side was asked to observe. */
    public static void resetObserversForTesting() {
        sObservers.clear();
        sProgressObservers.clear();
        sObserving = false;
    }

    /** Starts a new group with this device in it (Turn on sync). */
    public static void turnOn(String deviceName) {
        SyncJni.get().turnOn(deviceName);
    }

    /**
     * Turns sync off on this device: it keeps everything, leaves the group, and on its last device
     * deletes the group from the store.
     */
    public static void turnOff() {
        SyncJni.get().turnOff();
    }

    public static void removeDevice(String id) {
        SyncJni.get().removeDevice(id);
    }

    /**
     * Names a device of the group, this one or another ("My work laptop"); every device shows
     * the name once it has synced. {@code done} gets whether it changed: not for a name with
     * nothing in it, nor a device not in the group.
     */
    public static void renameDevice(String id, String name, Callback<Boolean> done) {
        SyncJni.get().renameDevice(id, name, done);
    }

    /** The group's devices, this one among them. */
    public static void devices(Callback<List<Device>> done) {
        SyncJni.get().devices(done);
    }

    @CalledByNative
    static void onDevices(
            Callback<List<Device>> done,
            String[] ids,
            String[] names,
            String[] platforms,
            long[] lastSynced,
            int[] flags,
            String[] added) {
        done.onResult(devicesOf(ids, names, platforms, lastSynced, flags, added));
    }

    /** The devices from the native side's parallel arrays; {@code flags}: 1 this, 2 inactive, 4 clock. */
    static List<Device> devicesOf(
            String[] ids,
            String[] names,
            String[] platforms,
            long[] lastSynced,
            int[] flags,
            String[] added) {
        List<Device> devices = new ArrayList<>();
        for (int i = 0; i < ids.length; i++) {
            devices.add(
                    new Device(
                            ids[i],
                            names[i],
                            platforms[i],
                            (flags[i] & 1) != 0,
                            lastSynced[i],
                            (flags[i] & 2) != 0,
                            (flags[i] & 4) != 0,
                            added[i]));
        }
        return devices;
    }

    /**
     * Adding a device, while sync is on: {@code onDigits} gets the 8 digits for the new device's
     * user to type ("1234 5678"; a later call replaces them), and {@code onHello} the name and
     * platform of the device that typed them; {@link #approveAddingDevice} lets it in. {@code
     * done} gets how adding ended: {@link #ADDED}, {@link #WRONG_CODE}, {@link #EXPIRED}, {@link
     * #UNREACHABLE} or {@link #REFUSED}.
     */
    public static void startAddingDevice(
            Callback<String> onDigits, Callback<String[]> onHello, Callback<Integer> done) {
        SyncJni.get().startAddingDevice(onDigits, onHello, done);
    }

    /**
     * "Add ‹device›?" yes: asks for the device's unlock over {@code activity}, then lets it in;
     * {@code done} of {@link #startAddingDevice} says so. {@code unlocked} gets whether the user
     * unlocked: if not, the question can be answered again until the code runs out.
     */
    public static void approveAddingDevice(Activity activity, Callback<Boolean> unlocked) {
        SyncJni.get().approveAddingDevice(activity, unlocked);
    }

    /** Stops showing the code; {@code done} isn't called. */
    public static void cancelAddingDevice() {
        SyncJni.get().cancelAddingDevice();
    }

    /**
     * Joining a group by typing the 8 digits a device of the group shows, while sync is off, as
     * {@code deviceName}: it waits up to the code's 10 minutes for the device that showed it to
     * say yes. While sync is on, it is refused ({@link #REFUSED}): this device already syncs.
     * This device's data goes to the group, so it asks for the unlock over {@code activity} first:
     * {@code unlocked} gets whether the user unlocked, and without it nothing joins and {@code done}
     * isn't called. {@code done} gets how it ended: {@link #JOINED}, {@link #WRONG_CODE} and the
     * others.
     */
    public static void joinWithCode(
            Activity activity,
            String digits,
            String deviceName,
            Callback<Boolean> unlocked,
            Callback<Integer> done) {
        SyncJni.get().joinWithCode(activity, digits, deviceName, unlocked, done);
    }

    /** Checks the store now (opening Settings → Sync): its list then has who joined since. */
    public static void checkNow() {
        SyncJni.get().checkNow();
    }

    /** A window came to the front: checks the store, unless a check ended moments ago. */
    public static void cameToFront() {
        SyncJni.get().cameToFront();
    }

    public static void cancelJoin() {
        SyncJni.get().cancelJoin();
    }

    /**
     * Restores a group from its recovery phrase as typed (24 words, each whole or by its first four
     * letters) while sync is off, as {@code deviceName}, once the device was unlocked over {@code
     * activity}, as for a code: {@code unlocked} gets whether it was. {@code done} gets {@link
     * #JOINED}, {@link #NOT_A_CODE} (the words aren't a phrase), {@link #REFUSED} (it opens no
     * group: it was replaced or removed, or ended with a device's removal) or {@link
     * #UNREACHABLE}. {@link #cancelJoin} stops it.
     */
    public static void restore(
            Activity activity,
            String words,
            String deviceName,
            Callback<Boolean> unlocked,
            Callback<Integer> done) {
        SyncJni.get().restore(activity, words, deviceName, unlocked, done);
    }

    /**
     * The group's recovery phrase: {@code done} gets where and when it was made ("Made on Pixel 9,
     * 24 December 2026", "" when that isn't known), or null for no phrase. By the time it answers,
     * {@link #hasPendingRecoveryPhrase} counts no words of one that is no longer the group's: a
     * page asks this before it offers them.
     */
    public static void recoveryPhrase(Callback<@Nullable String> done) {
        SyncJni.get().recoveryPhrase(done);
    }

    /**
     * Asks for the device's unlock over {@code activity}, then makes the group's recovery phrase,
     * or a new one that replaces it: {@code done} gets its 24 words, none when no phrase was made,
     * or null when the user didn't unlock.
     */
    public static void makeRecoveryPhrase(
            Activity activity, Callback<String @Nullable []> done) {
        SyncJni.get().makeRecoveryPhrase(activity, done);
    }

    /**
     * Whether there are words of the last phrase made that no page has shown yet (the page that
     * made it closed meanwhile): the old phrase stopped working, so a page offers them.
     */
    public static boolean hasPendingRecoveryPhrase() {
        return SyncJni.get().hasPendingRecoveryPhrase();
    }

    /**
     * Those words, after the device's unlock over {@code activity}: {@code done} gets none when
     * there are none any more, or null when the user didn't unlock.
     */
    public static void showRecoveryPhrase(
            Activity activity, Callback<String @Nullable []> done) {
        SyncJni.get().showRecoveryPhrase(activity, done);
    }

    /** A page showed the phrase's words: the service forgets them. */
    public static void recoveryPhraseShown() {
        SyncJni.get().recoveryPhraseShown();
    }

    /** Removes the group's recovery phrase: it stops working. */
    public static void removeRecoveryPhrase() {
        SyncJni.get().removeRecoveryPhrase();
    }

    /** What a notice is about (lb::SyncNotice's kinds). */
    public static final int NOTICE_NONE = 0;
    public static final int NOTICE_PHRASE = 1;
    public static final int NOTICE_DEVICE = 2;
    public static final int NOTICE_DEVICES = 3;

    /**
     * A notice of a recovery phrase or a device that came from another device
     * (lb/browser/sync/sync_news.h), with its words, the same on every platform.
     */
    public static final class Notice {
        public final int kind;
        /** NOTICE_DEVICE: the device's name. */
        public final String name;
        public final String title;
        public final String text;
        /** NOTICE_DEVICES: each device's name, then where and when it was added ("" if unknown). */
        public final String[] rows;
        /** What the list of devices says once the phrase or the device was removed from here. */
        public final String removed;

        public Notice(
                int kind, String name, String title, String text, String[] rows, String removed) {
            this.kind = kind;
            this.name = name;
            this.title = title;
            this.text = text;
            this.rows = rows;
            this.removed = removed;
        }
    }

    /**
     * The notice this device's user is due; null for none. Asked again only once the last one was
     * answered, put off or never shown.
     */
    public static void nextNotice(Callback<@Nullable Notice> done) {
        SyncJni.get().nextNotice(done);
    }

    @CalledByNative
    static void onNotice(
            Callback<@Nullable Notice> done,
            int kind,
            @JniType("std::u16string") String name,
            @JniType("std::u16string") String title,
            @JniType("std::u16string") String text,
            @JniType("std::vector<std::u16string>") String[] rows,
            @JniType("std::u16string") String removed) {
        done.onResult(
                kind == NOTICE_NONE ? null : new Notice(kind, name, title, text, rows, removed));
    }

    /** "It was me": the last notice doesn't come again. */
    public static void noticeAnswered() {
        SyncJni.get().noticeAnswered();
    }

    /** The last notice was closed without an answer: it waits for the browser's next start. */
    public static void noticePutOff() {
        SyncJni.get().noticePutOff();
    }

    /** Whether what the last notice is about is still there: {@code done} gets it. */
    public static void isNoticeDue(Callback<Boolean> done) {
        SyncJni.get().isNoticeDue(done);
    }

    /**
     * Removes the phrase or the device the last notice is about: {@code done} gets whether
     * something was removed, since the phrase may have been replaced or removed meanwhile.
     */
    public static void noticeRemove(Callback<Boolean> done) {
        SyncJni.get().noticeRemove(done);
    }

    /**
     * A device record's platform ("macos", "android", "windows", "linux") as people write it, as
     * every platform's device list says it (lb/browser/sync/device_platform.h): "macOS".
     */
    public static String platformDisplayName(String platform) {
        return SyncJni.get().platformDisplayName(platform);
    }

    /**
     * A device row's line under its name: its platform, then {@code synced} (when it last
     * synced), as "macOS · Last synced 5 minutes ago"; just {@code synced} for no platform.
     */
    public static String deviceStatusLine(String platform, String synced) {
        return SyncJni.get().deviceStatusLine(platform, synced);
    }

    /**
     * What the shell does for pinned tab sync (lb/browser/sync/pinned_sync.h): its windows hold
     * the shown spaces' tabs and save them a moment after they change.
     */
    public interface PinnedTabsShell {
        /** Saves now every window's space whose save is pending. */
        void saveShownSpaces();

        /**
         * Sync changed space {@code spaceId}'s saved tabs: a window showing it takes them, the
         * pinned tabs and the today tabs, in their order and groups.
         */
        void showSyncedTabs(String spaceId);

        /**
         * Space {@code spaceId} took the id {@code newId} (it met another device's space): a
         * window showing it shows it under the new id, its tabs unchanged.
         */
        void followSpace(String spaceId, String newId);
    }

    /** A device of the group a page can be sent to (Send to device, docs/ux.md §15). */
    public static final class SendTarget {
        public final String id;
        public final String name;

        public SendTarget(String id, String name) {
            this.id = id;
            this.name = name;
        }
    }

    /**
     * The group's other devices, as the last check left them: what Send to device offers. Empty
     * while sync is off or this is the group's only device.
     */
    public static List<SendTarget> sendTargets() {
        return sendTargetsOf(SyncJni.get().sendTargets());
    }

    /** The targets from the native side's flat list: each device's id, then its name. */
    static List<SendTarget> sendTargetsOf(String @Nullable [] flat) {
        List<SendTarget> targets = new ArrayList<>();
        if (flat == null) return targets;
        for (int i = 0; i + 1 < flat.length; i += 2) targets.add(new SendTarget(flat[i], flat[i + 1]));
        return targets;
    }

    /**
     * Whether a page sent here only needs its notice, as send_to_device.h's SentPageHasItsTab:
     * this device has the tab it was sent from and that tab shows the sent page. {@code mirror} is
     * the page that tab shows, or null if this device doesn't have it. Open tabs sync leaves the
     * page each device's tab shows alone, so a mirror showing another page doesn't do.
     */
    public static boolean sentPageHasItsTab(@Nullable String mirror, String url) {
        return url.equals(mirror);
    }

    /**
     * The space a page sent here opens in (lb::SentTabSpace, as on the desktop): {@code
     * sentSpace}, the one it was sent from, if this device has it; else {@code shownSpace} (""
     * for no window); else the first profile's first space. "" only when there are no spaces.
     */
    public static String sentTabSpace(String sentSpace, String shownSpace) {
        return SyncJni.get().sentTabSpace(sentSpace, shownSpace);
    }

    /**
     * The tabs the notice of a page sent here shows, in order, the first this device has
     * (lb::SentNoticeTabs): the tab it opened in ({@code openedIn}), then the sender's ({@code
     * sender}) if it shows the page ({@code senderMirror}, null if this device doesn't have it).
     */
    public static String[] sentNoticeTabs(
            String openedIn, String sender, @Nullable String senderMirror, String url) {
        return SyncJni.get()
                .sentNoticeTabs(openedIn, sender, senderMirror == null ? "" : senderMirror, url);
    }

    /** Whether a tab showing {@code url} can be sent: a web page (http or https). */
    public static boolean canSend(String url) {
        return url.startsWith("https://") || url.startsWith("http://");
    }

    /**
     * Sends the page a tab shows to the group's device {@code deviceId}: its link and title, the
     * space it is in and the tab's sync id ("" for none). It goes up with a check a few seconds
     * later, and opens there when that device next syncs.
     */
    public static void sendTab(
            String deviceId, String url, String title, String spaceId, String tabSyncId) {
        if (canSend(url)) SyncJni.get().sendTab(deviceId, url, title, spaceId, tabSyncId);
    }

    /** What opens the pages other devices send (lb/browser/sync/sent_tabs.h): the app's windows. */
    public interface SentTabsShell {
        /**
         * A page the device named {@code from} sent: if a tab here mirrors the one it was sent
         * from (its sync id is {@code tabSyncId}), only the "From ‹device›" notice shows, bringing
         * that tab up; otherwise it opens as a background today tab in space {@code spaceId}
         * (else the shown one), with the notice, which brings it up.
         */
        void openSentTab(String from, String url, String title, String spaceId, String tabSyncId);
    }

    private static @Nullable SentTabsShell sSentTabsShell;

    /**
     * Makes {@code shell} the one that opens sent pages (null: none, and pages wait on the sync
     * store until there is one).
     */
    public static void setSentTabsShell(@Nullable SentTabsShell shell) {
        if ((shell == null) != (sSentTabsShell == null)) SyncJni.get().connectSentTabs(shell != null);
        sSentTabsShell = shell;
    }

    @CalledByNative
    static void openSentTab(
            @JniType("std::string") String from,
            @JniType("std::string") String url,
            @JniType("std::string") String title,
            @JniType("std::string") String spaceId,
            @JniType("std::string") String tabSyncId) {
        if (sSentTabsShell != null) sSentTabsShell.openSentTab(from, url, title, spaceId, tabSyncId);
    }

    private static @Nullable PinnedTabsShell sPinnedTabsShell;

    /** Makes {@code shell} the one pinned tab sync calls (null: none). */
    public static void setPinnedTabsShell(@Nullable PinnedTabsShell shell) {
        if (shell != null && sPinnedTabsShell == null) SyncJni.get().connectPinnedTabs();
        sPinnedTabsShell = shell;
    }

    @CalledByNative
    static void saveShownSpaces() {
        if (sPinnedTabsShell != null) sPinnedTabsShell.saveShownSpaces();
    }

    @CalledByNative
    static void showSyncedTabs(@JniType("std::string") String spaceId) {
        if (sPinnedTabsShell != null) sPinnedTabsShell.showSyncedTabs(spaceId);
    }

    @CalledByNative
    static void followSpace(
            @JniType("std::string") String spaceId, @JniType("std::string") String newId) {
        if (sPinnedTabsShell != null) sPinnedTabsShell.followSpace(spaceId, newId);
    }

    /**
     * What the shell does for profile sync (lb/browser/sync/profile_sync.h): it makes and deletes
     * profiles as Settings › Profiles does.
     */
    public interface ProfilesShell {
        /** Makes a profile named {@code name}; its directory, or "" if it can't. */
        String createProfile(String name);

        /**
         * Deletes the profile in {@code dir} with its spaces and windows; false if it can't be
         * deleted here.
         */
        boolean deleteProfile(String dir);
    }

    private static @Nullable ProfilesShell sProfilesShell;

    /** Makes {@code shell} the one profile sync calls (null: none). */
    public static void setProfilesShell(@Nullable ProfilesShell shell) {
        if (shell != null && sProfilesShell == null) SyncJni.get().connectProfiles();
        sProfilesShell = shell;
    }

    @CalledByNative
    static @JniType("std::string") String createProfile(@JniType("std::u16string") String name) {
        return sProfilesShell != null ? sProfilesShell.createProfile(name) : "";
    }

    @CalledByNative
    static boolean deleteProfile(@JniType("std::string") String dir) {
        return sProfilesShell != null && sProfilesShell.deleteProfile(dir);
    }

    /**
     * For each synced pinned (or today) tab ({@code wantedIds} and {@code wantedLinks}), the index
     * of the one it is among the window's pinned (or today) tabs ({@code liveIds}, empty for none
     * yet, and {@code liveLinks}), or -1 for one to add: the tab with its id, else one with its
     * link that no synced tab is by id (lb::MatchSyncedTabs, lb-core's tabs::matching).
     */
    public static int[] matchSyncedTabs(
            String[] liveIds, String[] liveLinks, String[] wantedIds, String[] wantedLinks) {
        return SyncJni.get().matchSyncedTabs(liveIds, liveLinks, wantedIds, wantedLinks);
    }

    /**
     * Whether a synced group shows collapsed: as it is on this device ({@code collapsedHere}), or,
     * new here (null), collapsed; never while it holds the shown tab (lb::SyncedGroupCollapsed).
     */
    public static boolean syncedGroupCollapsed(
            @Nullable Boolean collapsedHere, boolean holdsShownTab) {
        return SyncJni.get()
                .syncedGroupCollapsed(
                        collapsedHere != null, Boolean.TRUE.equals(collapsedHere), holdsShownTab);
    }

    @NativeMethods
    public interface Natives {
        void observe();

        void connectPinnedTabs();

        void connectProfiles();

        void connectSentTabs(boolean connected);

        @JniType("std::vector<std::string>")
        String[] sendTargets();

        @JniType("std::string")
        String sentTabSpace(
                @JniType("std::string") String sentSpace,
                @JniType("std::string") String shownSpace);

        @JniType("std::vector<std::string>")
        String[] sentNoticeTabs(
                @JniType("std::string") String openedIn,
                @JniType("std::string") String sender,
                @JniType("std::string") String senderMirror,
                @JniType("std::string") String url);

        void sendTab(
                @JniType("std::string") String deviceId,
                @JniType("std::string") String url,
                @JniType("std::string") String title,
                @JniType("std::string") String spaceId,
                @JniType("std::string") String tabSyncId);

        int[] matchSyncedTabs(
                @JniType("std::vector<std::string>") String[] liveIds,
                @JniType("std::vector<std::string>") String[] liveLinks,
                @JniType("std::vector<std::string>") String[] wantedIds,
                @JniType("std::vector<std::string>") String[] wantedLinks);

        boolean syncedGroupCollapsed(
                boolean knownHere, boolean collapsedHere, boolean holdsShownTab);

        int state();

        int[] status();

        boolean syncs(int data);

        void setSyncs(int data, boolean on);

        long lastSynced();

        void turnOn(@JniType("std::string") String deviceName);

        void turnOff();

        void removeDevice(@JniType("std::string") String id);

        void renameDevice(
                @JniType("std::string") String id,
                @JniType("std::string") String name,
                Callback<Boolean> done);

        void devices(Callback<List<Device>> done);

        void startAddingDevice(
                Callback<String> onDigits,
                Callback<String[]> onHello,
                Callback<Integer> done);

        void approveAddingDevice(Activity activity, Callback<Boolean> unlocked);

        void cancelAddingDevice();

        void joinWithCode(
                Activity activity,
                @JniType("std::string") String digits,
                @JniType("std::string") String deviceName,
                Callback<Boolean> unlocked,
                Callback<Integer> done);

        void cancelJoin();

        void checkNow();

        void cameToFront();

        boolean asksAboutOwnData();

        void setReplaceOnJoin(boolean replace);

        void restore(
                Activity activity,
                @JniType("std::string") String words,
                @JniType("std::string") String deviceName,
                Callback<Boolean> unlocked,
                Callback<Integer> done);

        void recoveryPhrase(Callback<@Nullable String> done);

        void makeRecoveryPhrase(Activity activity, Callback<String @Nullable []> done);

        boolean hasPendingRecoveryPhrase();

        void showRecoveryPhrase(Activity activity, Callback<String @Nullable []> done);

        void recoveryPhraseShown();

        @JniType("std::string")
        String platformDisplayName(@JniType("std::string") String platform);

        @JniType("std::u16string")
        String deviceStatusLine(
                @JniType("std::string") String platform,
                @JniType("std::u16string") String synced);

        void removeRecoveryPhrase();

        void nextNotice(Callback<@Nullable Notice> done);

        void noticeAnswered();

        void noticePutOff();

        void isNoticeDue(Callback<Boolean> done);

        void noticeRemove(Callback<Boolean> done);
    }

    public static void setNativesForTesting(Natives natives) {
        SyncJni.setInstanceForTesting(natives);
    }
}
