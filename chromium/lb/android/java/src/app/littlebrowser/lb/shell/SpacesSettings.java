// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.Context;
import android.os.Bundle;

import androidx.preference.Preference;
import androidx.preference.PreferenceScreen;

import org.chromium.base.supplier.MonotonicObservableSupplier;
import org.chromium.base.supplier.ObservableSuppliers;
import org.chromium.base.supplier.SettableMonotonicObservableSupplier;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.settings.ChromeBaseSettingsFragment;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogManagerHolder;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.spaces.ArchiveStore;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.ArrayList;
import java.util.List;

/**
 * Settings › Spaces (docs/ux.md §5), as the desktop's: every space in order, its icon, name and
 * profile; tap one for its options (rename, icon, colour, move up or down, delete when every window
 * showing it has another space to go to), and New Space at the end. Edits go to the shared store
 * and every window shows them. Below, how long unused today tabs stay before they go to Archived
 * tabs (one setting for the browser, docs/ux.md, Auto-archive).
 */
@NullMarked
public class SpacesSettings extends ChromeBaseSettingsFragment {
    /** A space's options, in the order they are offered. */
    static final int RENAME = 0;
    static final int ICON = 1;
    static final int COLOUR = 2;
    static final int MOVE_UP = 3;
    static final int MOVE_DOWN = 4;
    static final int DELETE = 5;

    private final SettableMonotonicObservableSupplier<String> mPageTitle =
            ObservableSuppliers.createMonotonic();

    @Override
    public void onCreatePreferences(@Nullable Bundle savedInstanceState, @Nullable String rootKey) {
        mPageTitle.set(getString(R.string.lb_spaces));
        setPreferenceScreen(getPreferenceManager().createPreferenceScreen(requireContext()));
        show();
    }

    @Override
    public void onResume() {
        super.onResume();
        show(); // spaces may have changed in a window meanwhile
    }

    @Override
    public MonotonicObservableSupplier<String> getPageTitle() {
        return mPageTitle;
    }

    @Override
    public @AnimationType int getAnimationType() {
        return AnimationType.PROPERTY;
    }

    /**
     * The options for the space at {@code index} of {@code count}: moving only where it can go,
     * Delete only when {@code canDelete}.
     */
    static List<Integer> options(int index, int count, boolean canDelete) {
        List<Integer> options = new ArrayList<>(List.of(RENAME, ICON, COLOUR));
        if (index > 0) options.add(MOVE_UP);
        if (index < count - 1) options.add(MOVE_DOWN);
        if (canDelete) options.add(DELETE);
        return options;
    }

    static int labelOf(int option) {
        switch (option) {
            case RENAME:
                return R.string.lb_rename_space;
            case ICON:
                return R.string.lb_space_icon;
            case COLOUR:
                return R.string.lb_space_colour;
            case MOVE_UP:
                return R.string.lb_move_up;
            case MOVE_DOWN:
                return R.string.lb_move_down;
            default:
                return R.string.lb_delete_space;
        }
    }

    /** A space's row: its icon and name, and its profile below. */
    /** The label of auto-archive's setting {@code value}; the default's for one not known. */
    static int archiveLabelOf(int value) {
        return value >= 0 && value < AutoArchiveScreen.CHOICES.length
                ? AutoArchiveScreen.CHOICES[value]
                : AutoArchiveScreen.CHOICES[ArchiveStore.WEEK];
    }

    static String titleOf(Space space) {
        return space.icon + "  " + space.name;
    }

    /** Runs {@code option} on the space at {@code index}, once chosen; true if it was run. */
    static boolean apply(int option, Space space, int index, @Nullable LbPhoneShell shell) {
        switch (option) {
            case MOVE_UP:
                SpaceStore.move(space.id, index - 1);
                break;
            case MOVE_DOWN:
                SpaceStore.move(space.id, index + 1);
                break;
            case DELETE:
                if (shell == null || !shell.canDeleteSpace(space.id)) return false;
                shell.deleteSpace(space.id);
                return true;
            default:
                return false;
        }
        LbPhoneShell.changedEverywhere();
        return true;
    }

    private @Nullable ModalDialogManager dialogs() {
        Activity activity = getActivity();
        return activity instanceof ModalDialogManagerHolder holder
                ? holder.getModalDialogManager()
                : null;
    }

    private void show() {
        PreferenceScreen screen = getPreferenceScreen();
        Context context = getContext();
        if (screen == null || context == null) return;
        screen.removeAll();
        List<Space> spaces = SpaceStore.spaces();
        for (int i = 0; i < spaces.size(); i++) {
            Space space = spaces.get(i);
            Preference row = new Preference(context);
            row.setKey("space_" + space.id);
            row.setTitle(titleOf(space));
            row.setSummary(context.getString(R.string.lb_space_profile, Profiles.nameOf(space.profile)));
            final int index = i;
            final int count = spaces.size();
            row.setOnPreferenceClickListener(
                    p -> {
                        showOptions(space, index, count);
                        return true;
                    });
            screen.addPreference(row);
        }
        Preference add = new Preference(context);
        add.setKey("new_space");
        add.setTitle(R.string.lb_new_space);
        add.setOnPreferenceClickListener(
                p -> {
                    newSpace();
                    return true;
                });
        screen.addPreference(add);
        Preference archive = new Preference(context);
        archive.setKey("auto_archive");
        archive.setTitle(R.string.lb_archive_after);
        archive.setSummary(archiveLabelOf(ArchiveStore.setting()));
        archive.setOnPreferenceClickListener(
                p -> {
                    chooseAutoArchive();
                    return true;
                });
        screen.addPreference(archive);
        // Rows built again need grouping into cards again.
        notifyPreferencesUpdated();
    }

    private void showOptions(Space space, int index, int count) {
        ModalDialogManager dialogs = dialogs();
        Context context = getContext();
        if (dialogs == null || context == null) return;
        LbPhoneShell shell = LbPhoneShell.forProfile(Profiles.dirOf(getProfile()));
        List<Integer> options =
                options(index, count, shell != null && shell.canDeleteSpace(space.id));
        List<String> labels = new ArrayList<>();
        for (int option : options) labels.add(context.getString(labelOf(option)));
        ChoicePrompt.show(
                context,
                dialogs,
                titleOf(space),
                labels,
                picked -> choose(options.get(picked), space, index, shell, dialogs, context));
    }

    private void choose(
            int option,
            Space space,
            int index,
            @Nullable LbPhoneShell shell,
            ModalDialogManager dialogs,
            Context context) {
        switch (option) {
            case RENAME:
                TextPrompt.show(
                        context,
                        dialogs,
                        context.getString(R.string.lb_rename_space),
                        space.name,
                        name -> {
                            if (TextPrompt.trim(name).isEmpty()) return false;
                            SpaceStore.rename(space.id, TextPrompt.trim(name));
                            LbPhoneShell.changedEverywhere();
                            show();
                            return true;
                        });
                return;
            case ICON:
                List<String> icons = List.of(SpaceStore.icons());
                ChoicePrompt.show(
                        context,
                        dialogs,
                        context.getString(R.string.lb_space_icon),
                        icons,
                        picked -> {
                            SpaceStore.setIcon(space.id, icons.get(picked));
                            LbPhoneShell.changedEverywhere();
                            show();
                        });
                return;
            case COLOUR:
                String[] names = SpaceStore.colourNames();
                int[] hues = SpaceStore.colourHues();
                List<CharSequence> swatches = new ArrayList<>();
                for (int i = 0; i < names.length && i < hues.length; i++) {
                    swatches.add(SpacesSheet.colourLabel(names[i], hues[i]));
                }
                ChoicePrompt.show(
                        context,
                        dialogs,
                        context.getString(R.string.lb_space_colour),
                        swatches,
                        picked -> {
                            if (picked < hues.length) {
                                SpaceStore.setHue(space.id, hues[picked]);
                                LbPhoneShell.changedEverywhere();
                                show();
                            }
                        });
                return;
            case DELETE:
                SpacesSheet.confirmDelete(
                        context,
                        dialogs,
                        space,
                        id -> {
                            if (apply(DELETE, space, index, shell)) show();
                        });
                return;
            default:
                if (apply(option, space, index, shell)) show();
        }
    }

    private void chooseAutoArchive() {
        ModalDialogManager dialogs = dialogs();
        Context context = getContext();
        if (dialogs == null || context == null) return;
        List<String> labels = new ArrayList<>();
        for (int label : AutoArchiveScreen.CHOICES) labels.add(context.getString(label));
        ChoicePrompt.show(
                context,
                dialogs,
                context.getString(R.string.lb_archive_after),
                labels,
                picked -> {
                    ArchiveStore.setSetting(picked);
                    show();
                });
    }

    private void newSpace() {
        ModalDialogManager dialogs = dialogs();
        // Settings are its window's profile's: the new space is that profile's unless changed, and
        // that window shows it.
        String profile = Profiles.dirOf(getProfile());
        LbPhoneShell shell = LbPhoneShell.forProfile(profile);
        Context context = getContext();
        if (dialogs == null || shell == null || context == null) return;
        NewSpaceDialog.show(
                context,
                dialogs,
                Profiles.list(),
                profile.isEmpty() ? shell.windowProfile() : profile,
                (name, icon, hue, chosenProfile, newProfileName) -> {
                    shell.createSpace(name, icon, hue, chosenProfile, newProfileName);
                    show();
                });
    }
}
