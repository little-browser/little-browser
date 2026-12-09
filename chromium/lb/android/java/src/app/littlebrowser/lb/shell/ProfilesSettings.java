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
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.ArrayList;
import java.util.List;

/**
 * Settings › Profiles (docs/ux.md §5): every profile, managed without switching to it. Each row
 * names its spaces; tap one to rename it, or to delete it with its spaces and their tabs, after
 * asking (Profiles.canDelete: never the first profile, which Android starts with, nor one whose
 * spaces are all there are; nor the one this Settings page belongs to).
 */
@NullMarked
public class ProfilesSettings extends ChromeBaseSettingsFragment {
    static final int RENAME = 0;
    static final int DELETE = 1;

    private final SettableMonotonicObservableSupplier<String> mPageTitle =
            ObservableSuppliers.createMonotonic();

    @Override
    public void onCreatePreferences(@Nullable Bundle savedInstanceState, @Nullable String rootKey) {
        mPageTitle.set(getString(R.string.lb_profiles));
        setPreferenceScreen(getPreferenceManager().createPreferenceScreen(requireContext()));
        show();
    }

    @Override
    public void onResume() {
        super.onResume();
        show();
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
     * A profile's spaces: how many, then each with its icon, in order ("2 spaces: 🏠 Personal,
     * 💼 Work", as on the desktop); {@code none} without any.
     */
    static String spacesOf(List<Space> spaces, String dir, String none) {
        List<String> names = new ArrayList<>();
        for (Space space : spaces) {
            if (dir.equals(space.profile)) names.add(space.icon + " " + space.name);
        }
        if (names.isEmpty()) return none;
        return names.size() + (names.size() == 1 ? " space: " : " spaces: ")
                + String.join(", ", names);
    }

    /** A profile's options: Delete when the rule allows it and it isn't this page's own. */
    static List<Integer> options(boolean canDelete, boolean current) {
        List<Integer> options = new ArrayList<>(List.of(RENAME));
        if (canDelete && !current) options.add(DELETE);
        return options;
    }

    private @Nullable ModalDialogManager dialogs() {
        Activity activity = getActivity();
        return activity instanceof ModalDialogManagerHolder holder
                ? holder.getModalDialogManager()
                : null;
    }

    private String currentDir() {
        return Profiles.dirOf(getProfile());
    }

    private void show() {
        PreferenceScreen screen = getPreferenceScreen();
        Context context = getContext();
        if (screen == null || context == null) return;
        screen.removeAll();
        List<Space> spaces = SpaceStore.spaces();
        String current = currentDir();
        for (Profiles.Entry profile : Profiles.list()) {
            Preference row = new Preference(context);
            row.setKey("profile_" + profile.dir);
            row.setTitle(profile.name);
            String summary = spacesOf(spaces, profile.dir, context.getString(R.string.lb_no_spaces));
            if (profile.dir.equals(current)) {
                summary = context.getString(R.string.lb_this_profile) + " · " + summary;
            }
            row.setSummary(summary);
            row.setOnPreferenceClickListener(
                    p -> {
                        showOptions(profile, profile.dir.equals(current));
                        return true;
                    });
            screen.addPreference(row);
        }
        // Rows built again need grouping into cards again.
        notifyPreferencesUpdated();
    }

    private void showOptions(Profiles.Entry profile, boolean current) {
        ModalDialogManager dialogs = dialogs();
        Context context = getContext();
        if (dialogs == null || context == null) return;
        List<Integer> options = options(Profiles.canDelete(profile.dir), current);
        List<String> labels = new ArrayList<>();
        for (int option : options) {
            labels.add(
                    context.getString(
                            option == RENAME ? R.string.lb_rename_profile : R.string.lb_delete_profile));
        }
        ChoicePrompt.show(
                context,
                dialogs,
                profile.name,
                labels,
                picked -> {
                    if (options.get(picked) == RENAME) {
                        rename(profile, dialogs, context);
                    } else {
                        confirmDelete(profile, dialogs, context);
                    }
                });
    }

    private void rename(Profiles.Entry profile, ModalDialogManager dialogs, Context context) {
        TextPrompt.show(
                context,
                dialogs,
                context.getString(R.string.lb_rename_profile),
                profile.name,
                name -> {
                    if (TextPrompt.trim(name).isEmpty()) return false;
                    Profiles.rename(profile.dir, TextPrompt.trim(name));
                    LbPhoneShell.changedEverywhere();
                    show();
                    return true;
                });
    }

    private void confirmDelete(Profiles.Entry profile, ModalDialogManager dialogs, Context context) {
        ConfirmPrompt.show(
                context,
                dialogs,
                context.getString(R.string.lb_delete_profile_title, profile.name),
                context.getString(R.string.lb_delete_profile_confirm),
                context.getString(R.string.lb_delete),
                () -> {
                    LbPhoneShell.deleteProfile(profile.dir);
                    show();
                });
    }
}
