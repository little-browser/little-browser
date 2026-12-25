// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.text.InputType;
import android.text.format.DateUtils;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.EditText;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.RadioButton;
import android.widget.RadioGroup;
import android.widget.TextView;

import androidx.preference.Preference;
import androidx.preference.PreferenceCategory;
import androidx.preference.PreferenceScreen;
import androidx.preference.SwitchPreferenceCompat;

import org.chromium.base.Callback;
import org.chromium.base.ThreadUtils;
import org.chromium.base.supplier.MonotonicObservableSupplier;
import org.chromium.base.supplier.ObservableSuppliers;
import org.chromium.base.supplier.SettableMonotonicObservableSupplier;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.settings.ChromeBaseSettingsFragment;
import org.chromium.chrome.browser.settings.SettingsNavigationFactory;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogManager.ModalDialogType;
import org.chromium.ui.modaldialog.ModalDialogManagerHolder;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

import app.littlebrowser.lb.sync.Sync;
import app.littlebrowser.lb.sync.Sync.Device;

import java.util.List;

/**
 * Settings → Sync (docs/ux.md §15), as the desktop's dialog: off, it says what sync is, joins
 * another device's group by the code it shows, turns sync on with this device and restores a group
 * from its recovery phrase; on, the route, the devices (tap another to remove it), Add a device,
 * the recovery phrase (offered when sync is turned on here) and Turn off.
 */
@NullMarked
public class SyncSettings extends ChromeBaseSettingsFragment {
    /**
     * With sync on, the page is sync itself (how it syncs, the recovery phrase, Turn off, Join
     * another group) with a row for each section below; a sub-page opened from one of those rows
     * shows that section alone.
     */
    static final String EXTRA_SECTION = "app.littlebrowser.lb.sync.SECTION";

    /** With {@link #SECTION_DEVICES}: what is said above the devices. */
    static final String EXTRA_NOTE = "app.littlebrowser.lb.sync.NOTE";

    static final String SECTION_DEVICES = "devices";
    static final String SECTION_DATA = "data";

    /** No joining since the app started. */
    static final int JOIN_NONE = -1;
    /** Waiting for the other device's yes. */
    static final int JOIN_WAITING = -2;

    /** Where joining stands: {@link #JOIN_NONE}, {@link #JOIN_WAITING} or how it ended. */
    private static int sJoin = JOIN_NONE;

    /** Where restoring from a recovery phrase stands, as {@link #sJoin}. */
    private static int sRestore = JOIN_NONE;

    /** How the last Add a device ended when it didn't add one, as {@link #sJoin}. */
    private static int sAdd = JOIN_NONE;

    /** Sync was just turned on here: offer a recovery phrase once it is on. */
    private static boolean sOfferPhrase;

    /** A recovery phrase is being made: the page says so, and another tap does nothing. */
    private static boolean sMakingPhrase;

    /** Show the words asks for the unlock: another tap does nothing. */
    private static boolean sUnlockingWords;

    /** Making a recovery phrase failed, and no page has said so yet. */
    private static boolean sPhraseFailed;

    /**
     * The words the user has just unlocked, for the page showing to take, or for the one that is
     * back in a moment, made again as the phone turned. After that they
     * are the service's to keep, behind an unlock of their own.
     */
    private static String @Nullable [] sMadeWords;

    /**
     * What happens to this phone's own data on the next join (asked first when it has some):
     * replaced with the group's, or kept and added.
     */
    private static boolean sReplace;

    private final SettableMonotonicObservableSupplier<String> mPageTitle =
            ObservableSuppliers.createMonotonic();
    private final Runnable mChanged = this::changed;
    private final Runnable mProgress = this::progressed;
    /** Between onStart and onStop. */
    private boolean mStarted;
    /** Add a device is under way from this page: its code or "Add ‹device›?" shows. */
    private boolean mAdding;
    /** Which Add a device the callbacks are for: a cancelled one's come to nothing. */
    private int mAddAttempt;
    /** Add a device's question, once a device typed the code; gone once answered or the code ends. */
    private @Nullable PropertyModel mAddQuestion;
    /** Add a device's code, while it shows. */
    private @Nullable PropertyModel mCodeDialog;
    private @Nullable TextView mDigits;
    private @Nullable ImageButton mCopy;
    /** Said above the devices: what a notice's Remove did ({@link #EXTRA_NOTE}). */
    private @Nullable String mNote;
    /** The section this sub-page shows ({@link #SECTION_DEVICES}, {@link #SECTION_DATA}), or none. */
    private @Nullable String mSection;

    /** Right after Turn on sync, while the page is open: the recovery phrase is offered. */
    private boolean mOfferPhrase;

    /** A sub-page's title: the section's, or Sync for the page itself. */
    static int sectionTitle(@Nullable String section) {
        if (SECTION_DEVICES.equals(section)) return R.string.lb_sync_devices;
        if (SECTION_DATA.equals(section)) return R.string.lb_sync_what;
        return R.string.lb_sync;
    }

    static Bundle argsForSection(String section) {
        Bundle args = new Bundle();
        args.putString(EXTRA_SECTION, section);
        return args;
    }

    /** The devices, with {@code note} said above them: where a notice's Remove leads. */
    static Bundle argsForDevices(String note) {
        Bundle args = argsForSection(SECTION_DEVICES);
        args.putString(EXTRA_NOTE, note);
        return args;
    }

    @Override
    public void onCreatePreferences(@Nullable Bundle savedInstanceState, @Nullable String rootKey) {
        Bundle args = getArguments();
        mSection = args == null ? null : args.getString(EXTRA_SECTION);
        mNote = args == null ? null : args.getString(EXTRA_NOTE);
        mPageTitle.set(getString(sectionTitle(mSection)));
        setPreferenceScreen(getPreferenceManager().createPreferenceScreen(requireContext()));
        show();
    }

    @Override
    public void onStart() {
        super.onStart();
        mStarted = true;
        Sync.addObserver(mChanged);
        Sync.addProgressObserver(mProgress);
        // Opening it is a moment to look: the list then has the devices that joined since.
        Sync.checkNow();
        changed();
    }

    @Override
    public void onStop() {
        mStarted = false;
        Sync.removeObserver(mChanged);
        Sync.removeProgressObserver(mProgress);
        super.onStop();
    }

    @Override
    public void onDestroy() {
        // Leaving the page stops adding a device: its code can't show again.
        if (mAdding) {
            forgetCode();
            stopAdding();
        }
        Activity activity = getActivity();
        if (activity == null || !activity.isChangingConfigurations()) leftPage();
        super.onDestroy();
    }

    /** A step of a running check: the status card says how far it has got, nothing else. */
    private void progressed() {
        SyncCards.StatusPreference card = findPreference("status");
        if (card != null) card.update(Sync.status(), Sync.lastSynced());
    }

    /**
     * Sync changed, or the page shows: the rows, then the words of the phrase just made, or that
     * none was.
     */
    private void changed() {
        show();
        if (sPhraseFailed || sMadeWords != null) showMadePhrase();
    }

    @Override
    public MonotonicObservableSupplier<String> getPageTitle() {
        return mPageTitle;
    }

    @Override
    public @AnimationType int getAnimationType() {
        return AnimationType.PROPERTY;
    }

    /** The name other devices see: the one the phone's settings give it, or its model. */
    static String deviceName(Context context) {
        String name = Settings.Global.getString(context.getContentResolver(), "device_name");
        return name != null && !name.trim().isEmpty() ? name.trim() : Build.MODEL;
    }

    /** A device record's platform, as people say it. */
    static String platformName(String platform) {
        return Sync.platformDisplayName(platform);
    }

    /** A device's row: its name, and "(this device)" for this one. */
    static String titleOf(Context context, Device device) {
        return device.thisDevice
                ? context.getString(R.string.lb_sync_this_device, device.name)
                : device.name;
    }

    /** Below it: its platform, when it last synced, and what's wrong with it. */
    static String summaryOf(Context context, Device device, long now) {
        String synced =
                device.lastSynced < 0
                        ? context.getString(R.string.lb_sync_never)
                        : context.getString(
                                R.string.lb_sync_last_synced,
                                DateUtils.getRelativeTimeSpanString(
                                        device.lastSynced, now, DateUtils.MINUTE_IN_MILLIS));
        // The desktop's line too: "macOS · Last synced …".
        StringBuilder line = new StringBuilder(Sync.deviceStatusLine(device.platform, synced));
        if (!device.added.isEmpty()) line.append('\n').append(device.added);
        if (device.inactive) line.append('\n').append(context.getString(R.string.lb_sync_inactive));
        if (device.wrongClock) {
            line.append('\n').append(context.getString(R.string.lb_sync_wrong_clock));
        }
        return line.toString();
    }

    /** When this device last synced, as "Last synced 5 minutes ago". */
    static String lastSyncedText(Context context, long lastSynced, long now) {
        if (lastSynced < 0) return context.getString(R.string.lb_sync_never);
        if (now - lastSynced < DateUtils.MINUTE_IN_MILLIS) {
            return context.getString(R.string.lb_sync_just_now);
        }
        return context.getString(
                R.string.lb_sync_last_synced,
                DateUtils.getRelativeTimeSpanString(lastSynced, now, DateUtils.MINUTE_IN_MILLIS));
    }

    /** Each kind of data's switch title, as {@link Sync#DATA}. */
    static int dataTitle(int data) {
        switch (data) {
            case Sync.DATA_BOOKMARKS:
                return R.string.lb_sync_data_bookmarks;
            case Sync.DATA_SPACES:
                return R.string.lb_sync_data_spaces;
            case Sync.DATA_OPEN_TABS:
                return R.string.lb_sync_data_open_tabs;
            case Sync.DATA_ADDRESSES:
                return R.string.lb_sync_data_addresses;
            case Sync.DATA_HISTORY:
                return R.string.lb_sync_data_history;
            default:
                return R.string.lb_sync_data_settings;
        }
    }

    /** What joining's end says, or 0 when there is nothing to say. */
    static int joinMessage(int join) {
        switch (join) {
            case JOIN_WAITING:
                return R.string.lb_sync_join_waiting;
            case Sync.EXPIRED:
                return R.string.lb_sync_join_expired;
            case Sync.UNREACHABLE:
                return R.string.lb_sync_join_unreachable;
            case Sync.REFUSED:
                return R.string.lb_sync_join_refused;
            case Sync.WRONG_CODE:
                return R.string.lb_sync_join_wrong_code;
            default:
                return 0;
        }
    }

    /** What Add a device's end says when it didn't add one, or 0. */
    static int addMessage(int add) {
        switch (add) {
            case Sync.WRONG_CODE:
                return R.string.lb_sync_add_wrong_code;
            case Sync.EXPIRED:
                return R.string.lb_sync_add_expired;
            case Sync.UNREACHABLE:
                return R.string.lb_sync_add_unreachable;
            case Sync.OUTDATED:
                return R.string.lb_sync_add_outdated;
            case JOIN_NONE:
            case Sync.ADDED:
            case Sync.JOINED:
                return 0;
            default:
                return R.string.lb_sync_add_failed;
        }
    }

    /** Add a device ended this way (Sync's result). */
    static void addEnded(int result) {
        sAdd = result;
    }

    static int addState() {
        return sAdd;
    }

    /**
     * Joins with the 8 digits a device of the group shows, as typed, unless joining already, while
     * sync is off (the service refuses it while sync is on), once the device was unlocked over
     * {@code activity}: {@code unlocked} gets whether it was. The end goes to Sync's observers: the
     * page showing then, whichever it is.
     */
    static void joinWithCode(
            Activity activity, String digits, String deviceName, Callback<Boolean> unlocked) {
        if (sJoin == JOIN_WAITING || sRestore == JOIN_WAITING) {
            unlocked.onResult(false);
            return;
        }
        Sync.joinWithCode(
                activity,
                digits,
                deviceName,
                yes -> {
                    if (yes) {
                        sRestore = JOIN_NONE;
                        sJoin = JOIN_WAITING;
                        // Before the service joins, which takes the answer.
                        Sync.setReplaceOnJoin(sReplace);
                    }
                    unlocked.onResult(yes);
                },
                // Typed digits that aren't a code are a code typed wrong.
                result -> joinEnded(result == Sync.NOT_A_CODE ? Sync.WRONG_CODE : result));
    }

    private static void joinEnded(int result) {
        // Cancelled meanwhile: the page already moved on.
        if (sJoin != JOIN_WAITING) return;
        sJoin = result == Sync.JOINED ? JOIN_NONE : result;
        if (result == Sync.JOINED) sReplace = false;
        Sync.notifyObservers();
    }

    /**
     * A page was left for good: what joining, restoring or adding ended with has been seen (or
     * is past), so the next visit doesn't say it again. What is still under way stays.
     */
    static void leftPage() {
        if (sJoin != JOIN_WAITING) sJoin = JOIN_NONE;
        if (sRestore != JOIN_WAITING) sRestore = JOIN_NONE;
        sAdd = JOIN_NONE;
    }

    static void cancelJoin() {
        if (sJoin != JOIN_WAITING) return;
        Sync.cancelJoin();
        sJoin = JOIN_NONE;
    }

    static int joinState() {
        return sJoin;
    }

    /** The answer to "What happens to what's on this phone?", for the next join. */
    static void chooseOwnCopy(boolean replace) {
        sReplace = replace;
    }

    static boolean replacesOwnCopy() {
        return sReplace;
    }

    static void resetJoinForTesting() {
        sJoin = JOIN_NONE;
        sAdd = JOIN_NONE;
        sRestore = JOIN_NONE;
        sOfferPhrase = false;
        sReplace = false;
        sMakingPhrase = false;
        sUnlockingWords = false;
        sPhraseFailed = false;
        sMadeWords = null;
    }

    /** What restoring's end says, or 0 when there is nothing to say. */
    static int restoreMessage(int restore) {
        switch (restore) {
            case JOIN_WAITING:
                return R.string.lb_sync_restoring;
            case Sync.NOT_A_CODE:
                return R.string.lb_sync_restore_not_a_phrase;
            case Sync.UNREACHABLE:
                return R.string.lb_sync_restore_unreachable;
            case JOIN_NONE:
            case Sync.JOINED:
                return 0;
            default:
                return R.string.lb_sync_restore_refused;
        }
    }

    /**
     * Restores the group of a recovery phrase as typed, unless restoring or joining already, once
     * the device was unlocked over {@code activity}: {@code unlocked} gets whether it was. It keeps
     * this phone's data and adds it, as a join with nothing asked does; its end goes to Sync's
     * observers.
     */
    static void restore(
            Activity activity, String words, String deviceName, Callback<Boolean> unlocked) {
        if (sRestore == JOIN_WAITING || sJoin == JOIN_WAITING) {
            unlocked.onResult(false);
            return;
        }
        Sync.restore(
                activity,
                words,
                deviceName,
                yes -> {
                    if (yes) {
                        sJoin = JOIN_NONE;
                        sRestore = JOIN_WAITING;
                        Sync.setReplaceOnJoin(false);
                    }
                    unlocked.onResult(yes);
                },
                result -> {
                    if (sRestore != JOIN_WAITING) return;
                    sRestore = result == Sync.JOINED ? JOIN_NONE : result;
                    Sync.notifyObservers();
                });
    }

    static void cancelRestore() {
        if (sRestore != JOIN_WAITING) return;
        Sync.cancelJoin();
        sRestore = JOIN_NONE;
    }

    static int restoreState() {
        return sRestore;
    }

    /**
     * Turns sync on here, as a new group; once it is on, a recovery phrase is offered. A device
     * that was removed, or whose group is gone, first forgets its old group, as Turn off does
     * there.
     */
    static void turnOn(String deviceName) {
        sJoin = JOIN_NONE;
        sRestore = JOIN_NONE;
        sOfferPhrase = true;
        if (Sync.stopped(Sync.state())) Sync.turnOff();
        Sync.turnOn(deviceName);
    }

    /** Whether to offer a recovery phrase now: once, when sync is on after this device turned it on. */
    static boolean takePhraseOffer() {
        if (!sOfferPhrase || Sync.state() != Sync.ON) return false;
        sOfferPhrase = false;
        return true;
    }

    /** The phrase's words to write down, numbered, one a line. */
    static String phraseText(String[] words) {
        StringBuilder text = new StringBuilder();
        for (int i = 0; i < words.length; i++) {
            if (i > 0) text.append('\n');
            text.append(i + 1).append(". ").append(words[i]);
        }
        return text.toString();
    }

    /**
     * Makes the group's recovery phrase, or a new one, unless one is being made, once the device
     * was unlocked over {@code activity}; if it wasn't, nothing changed and nothing is said. The
     * page showing when the words come shows them; with none, the service keeps them.
     */
    static void makePhrase(Activity activity) {
        if (sMakingPhrase) return;
        sMakingPhrase = true;
        Sync.makeRecoveryPhrase(
                activity,
                words -> {
                    sMakingPhrase = false;
                    sPhraseFailed = words != null && words.length == 0;
                    offerWords(words);
                    Sync.notifyObservers();
                });
    }

    /** Show the words: of a phrase made while no page showed, once the device was unlocked. */
    private static void showKeptPhrase(Activity activity) {
        if (sUnlockingWords) return;
        sUnlockingWords = true;
        Sync.showRecoveryPhrase(
                activity,
                words -> {
                    sUnlockingWords = false;
                    offerWords(words);
                    // The page showing by now shows them; with none, the phrase ended meanwhile,
                    // which it then says.
                    Sync.notifyObservers();
                });
    }

    private static void offerWords(String @Nullable [] words) {
        if (words == null || words.length == 0) return;
        sMadeWords = words;
        ThreadUtils.postOnUiThreadDelayed(
                () -> {
                    if (sMadeWords == words) sMadeWords = null;
                },
                LockCover.BACK_WITHIN_MS);
    }

    static boolean makingPhrase() {
        return sMakingPhrase;
    }

    /**
     * The words of the phrase just made, taking them: the service then forgets them. An empty list
     * when making it failed; null when there are none.
     */
    static String @Nullable [] takePhraseWords() {
        if (sPhraseFailed) {
            sPhraseFailed = false;
            return new String[0];
        }
        String[] words = sMadeWords;
        sMadeWords = null;
        if (words != null) Sync.recoveryPhraseShown();
        return words;
    }

    private @Nullable ModalDialogManager dialogs() {
        Activity activity = getActivity();
        return activity instanceof ModalDialogManagerHolder holder
                ? holder.getModalDialogManager()
                : null;
    }

    private Preference row(String key, String title, @Nullable String summary) {
        Preference row = new Preference(requireContext());
        row.setKey(key);
        row.setTitle(title);
        if (summary != null) row.setSummary(summary);
        row.setSingleLineTitle(false);
        return row;
    }

    private Preference note(String key, String text) {
        Preference row = row(key, "", null);
        row.setTitle(null);
        row.setSummary(text);
        row.setSelectable(false);
        return row;
    }

    /** Builds the rows again, and has Settings group the new ones into cards. */
    private void show() {
        PreferenceScreen screen = getPreferenceScreen();
        if (screen == null || getContext() == null) return;
        build(screen, requireContext());
        notifyPreferencesUpdated();
        if (mSection == null && takePhraseOffer()) {
            // Right after Turn on sync, the page says why a recovery phrase is worth making,
            // above its button, for as long as the page is open: there's nothing to decline.
            mOfferPhrase = true;
            show();
        }
    }

    private void build(PreferenceScreen screen, Context context) {
        screen.removeAll();
        int state = Sync.state();
        if (sJoin == JOIN_WAITING || sRestore == JOIN_WAITING) {
            boolean restoring = sRestore == JOIN_WAITING;
            screen.addPreference(
                    note(
                            "join",
                            context.getString(
                                    restoring
                                            ? R.string.lb_sync_restoring
                                            : R.string.lb_sync_join_waiting)));
            Preference cancel = row("cancel", context.getString(R.string.lb_cancel), null);
            cancel.setOnPreferenceClickListener(
                    p -> {
                        if (restoring) {
                            cancelRestore();
                        } else {
                            cancelJoin();
                        }
                        show();
                        return true;
                    });
            screen.addPreference(cancel);
            return;
        }
        int message = joinMessage(sJoin);
        if (state == Sync.ON && mSection != null) {
            showSection(screen, context, mSection);
            return;
        }
        if (state == Sync.ON) {
            // With sync on, joining is refused: this device already syncs.
            if (sJoin == Sync.REFUSED) message = R.string.lb_sync_join_on;
            if (message != 0) screen.addPreference(note("join", context.getString(message)));
            showOn(screen, context);
            return;
        }
        if (state == Sync.LOADING) {
            screen.addPreference(note("loading", context.getString(R.string.lb_sync_loading)));
            return;
        }
        if (message != 0) screen.addPreference(note("join", context.getString(message)));
        int restored = restoreMessage(sRestore);
        if (restored != 0) screen.addPreference(note("restore", context.getString(restored)));
        if (state == Sync.REMOVED) {
            screen.addPreference(note("removed", context.getString(R.string.lb_sync_removed)));
        } else if (state == Sync.GROUP_GONE) {
            screen.addPreference(
                    note("group_gone", context.getString(R.string.lb_sync_group_gone)));
        }
        screen.addPreference(note("intro", context.getString(R.string.lb_sync_intro)));
        screen.addPreference(
                note("join_how", context.getString(R.string.lb_sync_join_how)));
        Preference type =
                row(
                        "type_code",
                        context.getString(R.string.lb_sync_type_code),
                        context.getString(R.string.lb_sync_type_code_summary));
        type.setOnPreferenceClickListener(
                p -> {
                    askCode();
                    return true;
                });
        screen.addPreference(type);
        Preference on =
                row(
                        "turn_on",
                        context.getString(R.string.lb_sync_turn_on),
                        context.getString(R.string.lb_sync_turn_on_summary));
        on.setOnPreferenceClickListener(
                p -> {
                    turnOn(deviceName(context));
                    return true;
                });
        screen.addPreference(on);
        Preference restore =
                row(
                        "use_phrase",
                        context.getString(R.string.lb_sync_restore),
                        context.getString(R.string.lb_sync_restore_summary));
        restore.setOnPreferenceClickListener(
                p -> {
                    askPhrase();
                    return true;
                });
        screen.addPreference(restore);
    }

    private void showOn(PreferenceScreen screen, Context context) {
        screen.addPreference(
                new SyncCards.StatusPreference(context, Sync.status(), Sync.lastSynced()));
        Preference devices =
                sectionRow(context, SECTION_DEVICES, R.string.lb_sync_devices_summary);
        devices.setIcon(R.drawable.lb_desktop);
        screen.addPreference(devices);
        Preference data = sectionRow(context, SECTION_DATA, R.string.lb_sync_what_summary);
        data.setIcon(R.drawable.lb_sync_what);
        screen.addPreference(data);
        PreferenceCategory phrase = new PreferenceCategory(context);
        phrase.setKey("phrase");
        phrase.setTitle(R.string.lb_sync_phrase);
        screen.addPreference(phrase);
        Sync.recoveryPhrase(made -> showPhrase(phrase, made));
        // The ways out, rare and apart: under their own heading, each saying what it does.
        PreferenceCategory thisDevice = new PreferenceCategory(context);
        thisDevice.setKey("this_device");
        thisDevice.setTitle(R.string.lb_sync_this_device_heading);
        screen.addPreference(thisDevice);
        Preference off =
                row(
                        "turn_off",
                        context.getString(R.string.lb_sync_turn_off),
                        context.getString(R.string.lb_sync_turn_off_summary));
        off.setIcon(R.drawable.lb_power);
        off.setOnPreferenceClickListener(
                p -> {
                    ModalDialogManager dialogs = dialogs();
                    if (dialogs == null) return true;
                    ConfirmPrompt.show(
                            context,
                            dialogs,
                            context.getString(R.string.lb_sync_turn_off_title),
                            context.getString(R.string.lb_sync_turn_off_confirm),
                            context.getString(R.string.lb_sync_turn_off_action),
                            Sync::turnOff);
                    return true;
                });
        thisDevice.addPreference(off);
        Preference other =
                row(
                        "join_other",
                        context.getString(R.string.lb_sync_join_other),
                        context.getString(R.string.lb_sync_join_other_summary));
        other.setIcon(R.drawable.lb_swap);
        other.setOnPreferenceClickListener(
                p -> {
                    ModalDialogManager dialogs = dialogs();
                    if (dialogs == null) return true;
                    // Once it has left, the page says how to join: type the other group's code.
                    ConfirmPrompt.show(
                            context,
                            dialogs,
                            context.getString(R.string.lb_sync_join_other_title),
                            context.getString(R.string.lb_sync_join_other_confirm),
                            context.getString(R.string.lb_sync_join_other_action),
                            Sync::turnOff);
                    return true;
                });
        thisDevice.addPreference(other);
    }

    /** A row that opens a section's sub-page. */
    private Preference sectionRow(Context context, String section, int summary) {
        Preference row =
                row(
                        "section_" + section,
                        context.getString(sectionTitle(section)),
                        context.getString(summary));
        row.setOnPreferenceClickListener(
                p -> {
                    SettingsNavigationFactory.createSettingsNavigation()
                            .startSettings(context, SyncSettings.class, argsForSection(section));
                    return true;
                });
        return row;
    }

    /** A sub-page: the devices and Add a device, or What syncs (a switch per kind of data). */
    private void showSection(PreferenceScreen screen, Context context, String section) {
        if (SECTION_DEVICES.equals(section)) {
            int added = addMessage(sAdd);
            if (added != 0) screen.addPreference(note("add_result", context.getString(added)));
            if (mNote != null && !mNote.isEmpty()) screen.addPreference(note("note", mNote));
            PreferenceCategory devices = new PreferenceCategory(context);
            devices.setKey("devices");
            screen.addPreference(devices);
            Sync.devices(list -> showDevices(devices, list));
            Preference add =
                    row(
                            "add",
                            context.getString(R.string.lb_sync_add_device),
                            context.getString(R.string.lb_sync_add_device_summary));
            add.setOnPreferenceClickListener(
                    p -> {
                        startAddingDevice();
                        return true;
                    });
            screen.addPreference(add);
            return;
        }
        for (int kind : Sync.DATA) {
            SwitchPreferenceCompat toggle = new SwitchPreferenceCompat(context);
            toggle.setKey("data_" + kind);
            toggle.setTitle(dataTitle(kind));
            toggle.setPersistent(false);
            toggle.setChecked(Sync.syncs(kind));
            toggle.setOnPreferenceChangeListener(
                    (p, on) -> {
                        Sync.setSyncs(kind, (Boolean) on);
                        return true;
                    });
            screen.addPreference(toggle);
        }
        screen.addPreference(note("data_note", context.getString(R.string.lb_sync_what_note)));
    }

    private void showDevices(PreferenceCategory category, List<Device> devices) {
        Context context = getContext();
        if (context == null) return;
        category.removeAll();
        long now = System.currentTimeMillis();
        for (Device device : devices) {
            Preference row =
                    row(
                            "device_" + device.id,
                            titleOf(context, device),
                            summaryOf(context, device, now));
            row.setOnPreferenceClickListener(
                    p -> {
                        askToRename(device);
                        return true;
                    });
            category.addPreference(row);
        }
        // The devices come after the rest: their rows need grouping into cards too.
        notifyPreferencesUpdated();
    }

    /**
     * The recovery phrase's rows: make one, or make a new one and remove it, with where and when it
     * was {@code made} (null: there is none). One whose words no page has shown yet has Show the
     * words instead.
     */
    private void showPhrase(PreferenceCategory category, @Nullable String made) {
        Context context = getContext();
        Activity activity = getActivity();
        if (context == null || activity == null) return;
        boolean has = made != null;
        boolean unseen = has && Sync.hasPendingRecoveryPhrase();
        category.removeAll();
        if (makingPhrase()) {
            category.addPreference(
                    note("phrase_state", context.getString(R.string.lb_sync_phrase_making)));
            notifyPreferencesUpdated();
            return;
        }
        // What the group has, with a tick or a warning sign, then the buttons.
        Preference state =
                row(
                        "phrase_state",
                        context.getString(
                                unseen
                                        ? R.string.lb_sync_phrase_ready_headline
                                        : has
                                                ? R.string.lb_sync_phrase_set_headline
                                                : R.string.lb_sync_phrase_none_headline),
                        context.getString(
                                        unseen
                                                ? R.string.lb_sync_phrase_ready
                                                : has
                                                        ? R.string.lb_sync_phrase_set
                                                        : mOfferPhrase
                                                                ? R.string.lb_sync_phrase_offer
                                                                : R.string.lb_sync_phrase_none)
                                + (made == null || made.isEmpty() ? "" : "\n" + made));
        state.setSelectable(false);
        state.setIcon(has ? R.drawable.lb_check_circle : R.drawable.lb_warning);
        category.addPreference(state);
        ModalDialogManager dialogs = dialogs();
        if (unseen) {
            Preference words =
                    new SyncCards.ButtonPreference(
                            context,
                            "phrase_show",
                            context.getString(R.string.lb_sync_phrase_show),
                            true);
            words.setOnPreferenceClickListener(
                    p -> {
                        showKeptPhrase(activity);
                        return true;
                    });
            category.addPreference(words);
            category.addPreference(removePhraseButton(context, dialogs));
        } else if (has) {
            Preference renew =
                    new SyncCards.ButtonPreference(
                            context,
                            "phrase_new",
                            context.getString(R.string.lb_sync_phrase_new),
                            true);
            renew.setOnPreferenceClickListener(
                    p -> {
                        if (dialogs == null) return true;
                        ConfirmPrompt.show(
                                context,
                                dialogs,
                                context.getString(R.string.lb_sync_phrase_new_title),
                                context.getString(R.string.lb_sync_phrase_new_confirm),
                                context.getString(R.string.lb_sync_phrase_new),
                                () -> {
                                    makePhrase(activity);
                                    show();
                                });
                        return true;
                    });
            category.addPreference(renew);
            category.addPreference(removePhraseButton(context, dialogs));
        } else {
            Preference make =
                    new SyncCards.ButtonPreference(
                            context,
                            "phrase_make",
                            context.getString(R.string.lb_sync_phrase_make),
                            true);
            make.setOnPreferenceClickListener(
                    p -> {
                        makePhrase(activity);
                        show();
                        return true;
                    });
            category.addPreference(make);
        }
        notifyPreferencesUpdated();
    }

    private Preference removePhraseButton(Context context, @Nullable ModalDialogManager dialogs) {
        Preference remove =
                new SyncCards.ButtonPreference(
                        context,
                        "phrase_remove",
                        context.getString(R.string.lb_sync_phrase_remove),
                        false);
        remove.setOnPreferenceClickListener(
                p -> {
                    if (dialogs == null) return true;
                    ConfirmPrompt.show(
                            context,
                            dialogs,
                            context.getString(R.string.lb_sync_phrase_remove_title),
                            context.getString(R.string.lb_sync_phrase_remove_confirm),
                            context.getString(R.string.lb_sync_remove),
                            () -> {
                                Sync.removeRecoveryPhrase();
                                show();
                            });
                    return true;
                });
        return remove;
    }

    /** The words of the phrase just made, or that none was, if this page shows. */
    private void showMadePhrase() {
        if (!mStarted || !isAdded()) return;
        ModalDialogManager dialogs = dialogs();
        if (dialogs == null) return;
        String[] words = takePhraseWords();
        if (words == null) return;
        Context context = requireContext();
        if (words.length == 0) {
            showText(
                    dialogs,
                    context.getString(R.string.lb_sync_phrase),
                    context.getString(R.string.lb_sync_phrase_failed),
                    null,
                    context.getString(R.string.lb_ok));
        } else {
            showText(
                    dialogs,
                    context.getString(R.string.lb_sync_phrase),
                    context.getString(R.string.lb_sync_phrase_write),
                    phraseText(words),
                    context.getString(R.string.lb_sync_phrase_written));
        }
    }

    /** A dialog with text, and below it, when given, the words in a larger monospaced font. */
    private void showText(
            ModalDialogManager dialogs,
            String title,
            String text,
            @Nullable String words,
            String button) {
        Context context = requireContext();
        LinearLayout body = new LinearLayout(context);
        body.setOrientation(LinearLayout.VERTICAL);
        int pad = Math.round(24 * context.getResources().getDisplayMetrics().density);
        body.setPadding(pad, pad / 2, pad, 0);
        TextView intro = new TextView(context);
        intro.setText(text);
        body.addView(intro);
        if (words != null) {
            TextView list = new TextView(context);
            list.setText(words);
            list.setTypeface(android.graphics.Typeface.MONOSPACE);
            list.setTextSize(16);
            list.setPadding(0, pad / 2, 0, 0);
            body.addView(list);
            keepOffScreenshots(body);
        }
        ModalDialogProperties.Controller controller =
                new ModalDialogProperties.Controller() {
                    @Override
                    public void onClick(PropertyModel m, int buttonType) {
                        dialogs.dismissDialog(m, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
                    }

                    @Override
                    public void onDismiss(PropertyModel m, int dismissalCause) {}
                };
        dialogs.showDialog(
                new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                        .with(ModalDialogProperties.CONTROLLER, controller)
                        .with(ModalDialogProperties.TITLE, title)
                        .with(ModalDialogProperties.CUSTOM_VIEW, body)
                        .with(ModalDialogProperties.POSITIVE_BUTTON_TEXT, button)
                        .with(
                                ModalDialogProperties.BUTTON_STYLES,
                                ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NO_NEGATIVE)
                        .build(),
                ModalDialogType.APP);
    }

    /** The dialog {@code body} shows in is in no screenshot, nor in Recents' picture. */
    static void keepOffScreenshots(View body) {
        body.addOnAttachStateChangeListener(
                new View.OnAttachStateChangeListener() {
                    @Override
                    public void onViewAttachedToWindow(View view) {
                        View window = view.getRootView();
                        // A dialog's window is its topmost view, with the window's own settings.
                        if (window.getLayoutParams()
                                instanceof WindowManager.LayoutParams settings) {
                            settings.flags |= WindowManager.LayoutParams.FLAG_SECURE;
                            view.getContext()
                                    .getSystemService(WindowManager.class)
                                    .updateViewLayout(window, settings);
                        }
                    }

                    @Override
                    public void onViewDetachedFromWindow(View view) {}
                });
    }

    /** Use a recovery phrase: a field for its 24 words, and Restore. */
    private void askPhrase() {
        ModalDialogManager dialogs = dialogs();
        if (dialogs == null) return;
        Context context = requireContext();
        LinearLayout body = new LinearLayout(context);
        body.setOrientation(LinearLayout.VERTICAL);
        int pad = Math.round(24 * context.getResources().getDisplayMetrics().density);
        body.setPadding(pad, pad / 2, pad, 0);
        TextView intro = new TextView(context);
        intro.setText(R.string.lb_sync_restore_intro);
        body.addView(intro);
        EditText field = new EditText(context);
        field.setInputType(
                InputType.TYPE_CLASS_TEXT
                        | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                        | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                        | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD);
        field.setMinLines(4);
        field.setGravity(Gravity.TOP | Gravity.START);
        field.setContentDescription(context.getString(R.string.lb_sync_phrase));
        body.addView(field);
        Activity activity = requireActivity();
        ModalDialogProperties.Controller controller =
                ConfirmPrompt.untilUnlocked(
                        dialogs,
                        unlocked ->
                                restore(
                                        activity,
                                        field.getText().toString(),
                                        deviceName(context),
                                        yes -> {
                                            unlocked.onResult(yes);
                                            if (yes) Sync.notifyObservers();
                                        }),
                        () -> {});
        dialogs.showDialog(
                new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                        .with(ModalDialogProperties.CONTROLLER, controller)
                        .with(ModalDialogProperties.TITLE, context.getString(R.string.lb_sync_restore))
                        .with(ModalDialogProperties.CUSTOM_VIEW, body)
                        .with(
                                ModalDialogProperties.POSITIVE_BUTTON_TEXT,
                                context.getString(R.string.lb_sync_restore_action))
                        .with(
                                ModalDialogProperties.NEGATIVE_BUTTON_TEXT,
                                context.getString(R.string.lb_cancel))
                        .with(
                                ModalDialogProperties.BUTTON_STYLES,
                                ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NEGATIVE_OUTLINE)
                        .build(),
                ModalDialogType.APP);
    }

    /** Type a code instead: what happens to this phone's data, then the field for the code. */
    private void askCode() {
        askOwnCopyThen(this::askCodeField, () -> {});
    }

    /**
     * A phone with data of its own says first what happens to it (keep it and add it, or replace
     * it with the group's, which asks once more, Back returning here), then goes on with {@code
     * then}; one without, or one that syncs already (joining is refused there), goes on at once.
     * {@code cancelled} runs when the question is cancelled.
     */
    private void askOwnCopyThen(Runnable then, Runnable cancelled) {
        sReplace = false;
        ModalDialogManager dialogs = dialogs();
        if (dialogs == null || Sync.state() == Sync.ON || !Sync.asksAboutOwnData()) {
            then.run();
            return;
        }
        Context context = requireContext();
        LinearLayout body = new LinearLayout(context);
        body.setOrientation(LinearLayout.VERTICAL);
        int pad = Math.round(24 * context.getResources().getDisplayMetrics().density);
        body.setPadding(pad, pad / 2, pad, 0);
        RadioGroup choice = new RadioGroup(context);
        RadioButton keep = new RadioButton(context);
        keep.setId(View.generateViewId());
        keep.setText(R.string.lb_sync_keep_own);
        choice.addView(keep);
        TextView keepDetail = new TextView(context);
        keepDetail.setText(R.string.lb_sync_keep_own_detail);
        choice.addView(keepDetail);
        RadioButton replace = new RadioButton(context);
        replace.setId(View.generateViewId());
        replace.setText(R.string.lb_sync_replace_own);
        choice.addView(replace);
        TextView replaceDetail = new TextView(context);
        replaceDetail.setText(R.string.lb_sync_replace_own_detail);
        choice.addView(replaceDetail);
        choice.check(keep.getId());
        body.addView(choice);
        ModalDialogProperties.Controller controller =
                new ModalDialogProperties.Controller() {
                    private boolean mAnswered;

                    @Override
                    public void onClick(PropertyModel m, int buttonType) {
                        if (buttonType != ModalDialogProperties.ButtonType.POSITIVE) {
                            dialogs.dismissDialog(m, DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
                            return;
                        }
                        mAnswered = true;
                        dialogs.dismissDialog(m, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
                        if (choice.getCheckedRadioButtonId() != replace.getId()) {
                            then.run();
                            return;
                        }
                        ConfirmPrompt.show(
                                context,
                                dialogs,
                                context.getString(R.string.lb_sync_replace_sure_title),
                                context.getString(R.string.lb_sync_replace_sure),
                                context.getString(R.string.lb_sync_replace_action),
                                context.getString(R.string.lb_back),
                                () -> {
                                    chooseOwnCopy(true);
                                    then.run();
                                },
                                // Back asks the question again; a page going away cancels.
                                () -> {
                                    if (isResumed()) {
                                        askOwnCopyThen(then, cancelled);
                                    } else {
                                        cancelled.run();
                                    }
                                });
                    }

                    @Override
                    public void onDismiss(PropertyModel m, int dismissalCause) {
                        // Cancel, the back key, or the page going away.
                        if (!mAnswered) cancelled.run();
                    }
                };
        dialogs.showDialog(
                new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                        .with(ModalDialogProperties.CONTROLLER, controller)
                        .with(
                                ModalDialogProperties.TITLE,
                                context.getString(R.string.lb_sync_own_copy_title))
                        .with(ModalDialogProperties.CUSTOM_VIEW, body)
                        .with(
                                ModalDialogProperties.POSITIVE_BUTTON_TEXT,
                                context.getString(R.string.lb_sync_continue))
                        .with(
                                ModalDialogProperties.NEGATIVE_BUTTON_TEXT,
                                context.getString(R.string.lb_cancel))
                        .with(
                                ModalDialogProperties.BUTTON_STYLES,
                                ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NEGATIVE_OUTLINE)
                        .build(),
                ModalDialogType.APP);
    }

    /** The field for the 8 digits a device that syncs shows, and Join. */
    private void askCodeField() {
        ModalDialogManager dialogs = dialogs();
        if (dialogs == null) return;
        Context context = requireContext();
        LinearLayout body = new LinearLayout(context);
        body.setOrientation(LinearLayout.VERTICAL);
        int pad = Math.round(24 * context.getResources().getDisplayMetrics().density);
        body.setPadding(pad, pad / 2, pad, 0);
        TextView intro = new TextView(context);
        intro.setText(R.string.lb_sync_type_code_intro);
        body.addView(intro);
        EditText field = new EditText(context);
        // Digits, with the space or dash a pasted code has.
        field.setInputType(InputType.TYPE_CLASS_PHONE);
        field.setHint("1234 5678");
        field.setContentDescription(context.getString(R.string.lb_sync_code));
        body.addView(field);
        Activity activity = requireActivity();
        ModalDialogProperties.Controller controller =
                ConfirmPrompt.untilUnlocked(
                        dialogs,
                        unlocked ->
                                joinWithCode(
                                        activity,
                                        field.getText().toString(),
                                        deviceName(context),
                                        yes -> {
                                            unlocked.onResult(yes);
                                            if (yes) Sync.notifyObservers();
                                        }),
                        () -> {});
        dialogs.showDialog(
                new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                        .with(ModalDialogProperties.CONTROLLER, controller)
                        .with(
                                ModalDialogProperties.TITLE,
                                context.getString(R.string.lb_sync_type_code))
                        .with(ModalDialogProperties.CUSTOM_VIEW, body)
                        .with(
                                ModalDialogProperties.POSITIVE_BUTTON_TEXT,
                                context.getString(R.string.lb_sync_join_action))
                        .with(
                                ModalDialogProperties.NEGATIVE_BUTTON_TEXT,
                                context.getString(R.string.lb_cancel))
                        .with(
                                ModalDialogProperties.BUTTON_STYLES,
                                ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NEGATIVE_OUTLINE)
                        .build(),
                ModalDialogType.APP);
    }

    /**
     * A device's row: a field with its name, to change it, and for another device Remove, which
     * asks once more.
     */
    private void askToRename(Device device) {
        ModalDialogManager dialogs = dialogs();
        if (dialogs == null) return;
        Context context = requireContext();
        LinearLayout body = new LinearLayout(context);
        body.setOrientation(LinearLayout.VERTICAL);
        int pad = Math.round(24 * context.getResources().getDisplayMetrics().density);
        body.setPadding(pad, pad / 2, pad, 0);
        TextView intro = new TextView(context);
        intro.setText(R.string.lb_sync_rename_intro);
        body.addView(intro);
        EditText field = new EditText(context);
        field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
        field.setText(device.name);
        field.setSelectAllOnFocus(true);
        field.setContentDescription(context.getString(R.string.lb_sync_device_name));
        body.addView(field);
        ModalDialogProperties.Controller controller =
                new ModalDialogProperties.Controller() {
                    @Override
                    public void onClick(PropertyModel m, int buttonType) {
                        if (buttonType == ModalDialogProperties.ButtonType.POSITIVE) {
                            dialogs.dismissDialog(m, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
                            rename(device.id, field.getText().toString(), mChanged);
                            return;
                        }
                        dialogs.dismissDialog(m, DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
                        if (!device.thisDevice) askToRemove(device);
                    }

                    @Override
                    public void onDismiss(PropertyModel m, int dismissalCause) {}
                };
        dialogs.showDialog(
                renameDialog(context, controller, body, device.thisDevice), ModalDialogType.APP);
    }

    /**
     * Rename's dialog: Save, filled, and beside it Cancel (this device) or Remove… (another),
     * outlined.
     */
    static PropertyModel renameDialog(
            Context context,
            ModalDialogProperties.Controller controller,
            View body,
            boolean thisDevice) {
        return new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                .with(ModalDialogProperties.CONTROLLER, controller)
                .with(ModalDialogProperties.TITLE, context.getString(R.string.lb_sync_rename_title))
                .with(ModalDialogProperties.CUSTOM_VIEW, body)
                .with(
                        ModalDialogProperties.POSITIVE_BUTTON_TEXT,
                        context.getString(R.string.lb_sync_save))
                .with(
                        ModalDialogProperties.NEGATIVE_BUTTON_TEXT,
                        context.getString(
                                thisDevice ? R.string.lb_cancel : R.string.lb_sync_device_remove))
                .with(
                        ModalDialogProperties.BUTTON_STYLES,
                        ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NEGATIVE_OUTLINE)
                .build();
    }

    /** Names device {@code id}; the page shows the list again once it changed. */
    static void rename(String id, String name, Runnable changed) {
        Sync.renameDevice(
                id,
                name,
                renamed -> {
                    if (renamed) changed.run();
                });
    }

    private void askToRemove(Device device) {
        ModalDialogManager dialogs = dialogs();
        if (dialogs == null) return;
        Context context = requireContext();
        ConfirmPrompt.show(
                context,
                dialogs,
                context.getString(R.string.lb_sync_remove_title, device.name),
                context.getString(R.string.lb_sync_remove_confirm),
                context.getString(R.string.lb_sync_remove),
                () -> {
                    mNote = null; // done, or no longer the question
                    Sync.removeDevice(device.id);
                });
    }

    /**
     * Add a device: 8 digits to type on the new device, until it answers; then "Add ‹device›?".
     * The code's dialog shows at once, saying it is making it, and another tap does nothing
     * meanwhile.
     */
    private void startAddingDevice() {
        ModalDialogManager dialogs = dialogs();
        if (dialogs == null || mAdding) return;
        Context context = requireContext();
        mAdding = true;
        int attempt = ++mAddAttempt;
        sAdd = JOIN_NONE;
        mNote = null;
        show();
        showCode(context, dialogs);
        Sync.startAddingDevice(
                digits -> {
                    if (isAttempt(attempt)) showDigits(digits);
                },
                hello -> {
                    if (!isAttempt(attempt)) return;
                    closeCode(dialogs);
                    String name = hello[0].isEmpty() ? platformName(hello[1]) : hello[0];
                    Activity activity = requireActivity();
                    // Add lets it in once the device was unlocked; until then, or the code's end,
                    // the question stays.
                    mAddQuestion =
                            ConfirmPrompt.showUntilUnlocked(
                                    context,
                                    dialogs,
                                    context.getString(R.string.lb_sync_add_title, name),
                                    hello[1].isEmpty() ? "" : platformName(hello[1]),
                                    context.getString(R.string.lb_sync_add),
                                    unlocked -> Sync.approveAddingDevice(activity, unlocked),
                                    () -> {
                                        if (isAttempt(attempt)) stopAdding();
                                    });
                },
                result -> {
                    addEnded(result);
                    if (!isAttempt(attempt)) return;
                    mAdding = false;
                    closeCode(dialogs);
                    closeAddQuestion(dialogs);
                    show();
                });
    }

    /** Whether callbacks of Add a device {@code attempt} still count: it is this page's latest. */
    private boolean isAttempt(int attempt) {
        return mAdding && attempt == mAddAttempt && isAdded();
    }

    /** "Add ‹device›?" goes with its code: there is nothing left to say yes to. */
    private void closeAddQuestion(ModalDialogManager dialogs) {
        PropertyModel question = mAddQuestion;
        mAddQuestion = null;
        if (question != null) {
            dialogs.dismissDialog(question, DialogDismissalCause.DISMISSED_BY_NATIVE);
        }
    }

    /** Stops adding: its callbacks come to nothing, and the service stops showing the code. */
    private void stopAdding() {
        mAdding = false;
        mAddAttempt++;
        Sync.cancelAddingDevice();
    }

    /** The code's dialog, at once: the digits show once they are made. */
    private void showCode(Context context, ModalDialogManager dialogs) {
        LinearLayout body = new LinearLayout(context);
        body.setOrientation(LinearLayout.VERTICAL);
        float density = context.getResources().getDisplayMetrics().density;
        int pad = Math.round(24 * density);
        body.setPadding(pad, pad / 2, pad, 0);
        TextView type = new TextView(context);
        type.setText(R.string.lb_sync_add_type);
        body.addView(type);
        LinearLayout row = new LinearLayout(context);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        TextView digits = new TextView(context);
        digits.setText(R.string.lb_sync_making_code);
        digits.setTextIsSelectable(true);
        row.addView(digits);
        ImageButton copy = new ImageButton(context);
        copy.setImageResource(R.drawable.lb_copy_link);
        copy.setBackground(null);
        copy.setContentDescription(context.getString(R.string.lb_sync_copy_code));
        copy.setVisibility(View.GONE);
        copy.setOnClickListener(
                v -> CopyText.copy(context, digits.getText().toString(), R.string.lb_sync_copied));
        row.addView(copy);
        body.addView(row);
        TextView once = new TextView(context);
        once.setText(R.string.lb_sync_add_once);
        body.addView(once);
        mDigits = digits;
        mCopy = copy;
        ModalDialogProperties.Controller controller =
                new ModalDialogProperties.Controller() {
                    @Override
                    public void onClick(PropertyModel m, int buttonType) {
                        dialogs.dismissDialog(m, DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
                    }

                    @Override
                    public void onDismiss(PropertyModel m, int dismissalCause) {
                        // Cancel, the back key or the page going away; not a device answering.
                        if (mCodeDialog == m) {
                            forgetCode();
                            stopAdding();
                        }
                    }
                };
        mCodeDialog =
                new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                        .with(ModalDialogProperties.CONTROLLER, controller)
                        .with(
                                ModalDialogProperties.TITLE,
                                context.getString(R.string.lb_sync_add_device))
                        .with(ModalDialogProperties.CUSTOM_VIEW, body)
                        .with(
                                ModalDialogProperties.NEGATIVE_BUTTON_TEXT,
                                context.getString(R.string.lb_cancel))
                        .build();
        dialogs.showDialog(mCodeDialog, ModalDialogType.APP);
    }

    /** The digits to type, once made (a later call replaces them). */
    private void showDigits(String digits) {
        if (mDigits == null || mCopy == null) return;
        mDigits.setText(digits);
        mDigits.setTextAppearance(android.R.style.TextAppearance_Material_Headline);
        mCopy.setVisibility(View.VISIBLE);
    }

    private void forgetCode() {
        mCodeDialog = null;
        mDigits = null;
        mCopy = null;
    }

    /** Closes the code once a device answered it or adding ended, without cancelling it. */
    private void closeCode(ModalDialogManager dialogs) {
        PropertyModel dialog = mCodeDialog;
        forgetCode();
        if (dialog != null) dialogs.dismissDialog(dialog, DialogDismissalCause.ACTION_ON_CONTENT);
    }
}
