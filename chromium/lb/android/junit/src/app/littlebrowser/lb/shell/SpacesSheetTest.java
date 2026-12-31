// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.view.MenuItem;
import android.view.MotionEvent;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.PopupMenu;
import android.widget.TextView;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowPopupMenu;

import org.chromium.base.Callback;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.chrome.browser.settings.SettingsNavigationFactory;
import org.chromium.chrome.browser.tabmodel.TabModel;
import org.chromium.chrome.browser.tabmodel.TabModelSelector;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetController;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetType;
import org.chromium.components.browser_ui.settings.SettingsNavigation;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;
import org.chromium.ui.util.ColorUtils;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** The spaces sheet: a row per space, then incognito and New space, and what tapping each does. */
@RunWith(BaseRobolectricTestRunner.class)
public class SpacesSheetTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private LbPhoneShell mShell;
    @Mock private BottomSheetController mSheets;
    @Mock private ModalDialogManager mDialogs;
    @Mock private TabModelSelector mSelector;
    @Mock private TabModel mIncognitoModel;
    @Mock private SpaceStore.Natives mStore;
    @Mock private Profiles.Natives mProfiles;

    private Activity mActivity;
    private SpacesSheet mSheet;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        SpaceStore.setNativesForTesting(mStore);
        doReturn("Space 3").when(mStore).nextName();
        doReturn("📚").when(mStore).nextIcon();
        doReturn(new String[0]).when(mStore).offeredIcons();
        doReturn(new String[0]).when(mStore).colourNames();
        doReturn(new int[0]).when(mStore).colourHues();
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new Space("a", "Personal", "🏠", 220, "Default"),
                                        new Space("b", "Work", "💼", 30, "Default"))))
                .when(mShell)
                .spaces();
        doReturn("a").when(mShell).currentSpaceId();
        doReturn(mSelector).when(mShell).selector();
        doReturn(mIncognitoModel).when(mSelector).getModel(true);
        doReturn("Default").when(mShell).windowProfile();
        Profiles.setNativesForTesting(mProfiles);
        doReturn(new String[] {"Default", "Profile 1"}).when(mProfiles).dirs();
        doReturn(new String[] {"", "Work"}).when(mProfiles).names();
        mSheet = new SpacesSheet(mActivity, mShell, mSheets, mDialogs);
    }

    private ViewGroup column() {
        return (ViewGroup) ((ViewGroup) mSheet.getContentView()).getChildAt(0);
    }

    // Under the sheet's title, the rows.
    private ViewGroup rows() {
        return (ViewGroup) column().getChildAt(1);
    }

    // As tall as its rows, with the grab handle on top.
    @Test
    public void theSheetFitsItsRowsUnderAGrabHandle() {
        assertEquals(
                org.chromium.components.browser_ui.bottomsheet.BottomSheetContent.HeightMode
                        .WRAP_CONTENT,
                mSheet.getFullHeightRatio(),
                0);
        assertTrue(mSheet.showHandlebar());
    }

    @Test
    public void aTitleThenARowPerSpaceThenIncognitoNewSpaceAndSettings() {
        assertEquals(
                mActivity.getString(R.string.lb_spaces),
                ((TextView) column().getChildAt(0)).getText().toString());
        assertEquals(5, rows().getChildCount());
        assertEquals("Personal", label(0).getText().toString());
        assertEquals("Work", label(1).getText().toString());
        assertEquals(mActivity.getString(R.string.lb_new_space), label(3).getText().toString());
        assertEquals(
                mActivity.getString(R.string.lb_manage_spaces), label(4).getText().toString());
    }

    // A space's row says its profile and how many tabs it has; the shown space's is marked.
    @Test
    public void aSpacesRowHasItsProfileAndTabsAndTheShownOneIsMarked() {
        doReturn(3).when(mShell).tabCountOf("a");
        doReturn(1).when(mShell).tabCountOf("b");
        mSheet = new SpacesSheet(mActivity, mShell, mSheets, mDialogs);
        assertEquals(
                mActivity.getString(R.string.lb_space_subtitle, Profiles.DEFAULT_NAME, "3 tabs"),
                detail(0).getText().toString());
        assertEquals(
                mActivity.getString(R.string.lb_space_subtitle, Profiles.DEFAULT_NAME, "1 tab"),
                detail(1).getText().toString());
        assertTrue(rows().getChildAt(0).isSelected());
        assertFalse(rows().getChildAt(1).isSelected());
        // The disc: the space's icon.
        assertEquals("🏠", ((TextView) ((ViewGroup) rows().getChildAt(0)).getChildAt(0)).getText());
    }

    // The shown space's row is on a colour, the others on the sheet: each reads on it, its name,
    // second line and handle.
    @Test
    public void theRowsRead() {
        assertRowsRead(0, 1);
    }

    @Test
    @Config(qualifiers = "night")
    public void theRowsReadInDarkMode() {
        assertRowsRead(0, 1);
    }

    // Over the incognito tabs, whose row is the marked one, the sheet is the theme's too.
    @Test
    public void theRowsReadOverIncognito() {
        doReturn(true).when(mSelector).isIncognitoSelected();
        mSheet = new SpacesSheet(mActivity, mShell, mSheets, mDialogs);
        assertRowsRead(2, 0);
    }

    @Test
    @Config(qualifiers = "night")
    public void theRowsReadOverIncognitoInDarkMode() {
        doReturn(true).when(mSelector).isIncognitoSelected();
        mSheet = new SpacesSheet(mActivity, mShell, mSheets, mDialogs);
        assertRowsRead(2, 0);
    }

    private void assertRowsRead(int marked, int other) {
        assertEquals(0xff, Color.alpha(background(marked)));
        assertEquals(Color.TRANSPARENT, background(other));
        // Chromium's sheet under the rows.
        int sheet = ColorUtils.inNightMode(mActivity) ? 0xff2a2b30 : Color.WHITE;
        for (int row : new int[] {marked, other}) {
            int on = row == marked ? background(row) : sheet;
            List<TextView> texts = new ArrayList<>();
            texts.add((TextView) texts(row).getChildAt(0));
            texts.add(detail(row));
            // A space's handle; incognito's row has none.
            ViewGroup views = (ViewGroup) rows().getChildAt(row);
            if (row < 2) texts.add((TextView) views.getChildAt(2));
            for (TextView text : texts) {
                double contrast =
                        androidx.core.graphics.ColorUtils.calculateContrast(
                                text.getCurrentTextColor(), on);
                assertTrue(text.getText() + " " + contrast, contrast >= 4.5);
            }
        }
    }

    private int background(int row) {
        return ((GradientDrawable) rows().getChildAt(row).getBackground())
                .getColor()
                .getDefaultColor();
    }

    // Incognito's row says how many are open; it is the marked one while they are shown.
    @Test
    public void theIncognitoRowCountsItsTabs() {
        doReturn(2).when(mIncognitoModel).getCount();
        doReturn(true).when(mSelector).isIncognitoSelected();
        mSheet = new SpacesSheet(mActivity, mShell, mSheets, mDialogs);
        assertEquals(mActivity.getString(R.string.lb_incognito_subtitle, 2), detail(2).getText());
        assertTrue(rows().getChildAt(2).isSelected());
        assertFalse(rows().getChildAt(0).isSelected());
    }

    // The last row opens Settings' Spaces page.
    @Test
    public void manageSpacesOpensSettings() {
        SettingsNavigation settings = mock(SettingsNavigation.class);
        SettingsNavigationFactory.setInstanceForTesting(settings);
        rows().getChildAt(4).performClick();
        verify(settings).startSettings(mActivity, SpacesSettings.class);
        verify(mSheets).hideContent(mSheet, true);
    }

    // A row: its icon, then its name over its detail, then (a space's) its drag handle.
    private TextView label(int row) {
        return (TextView) texts(row).getChildAt(0);
    }

    private TextView detail(int row) {
        return (TextView) texts(row).getChildAt(1);
    }

    private ViewGroup texts(int row) {
        return (ViewGroup) ((ViewGroup) rows().getChildAt(row)).getChildAt(1);
    }

    private View handle(int row) {
        return ((ViewGroup) rows().getChildAt(row)).getChildAt(2);
    }

    // Lays the rows out 100 px tall, one under the other, as the sheet would.
    private void layOutRows() {
        for (int i = 0; i < rows().getChildCount(); i++) {
            View row = rows().getChildAt(i);
            row.layout(0, i * 100, 500, i * 100 + 100);
            if (i < 2) handle(i).layout(450, 0, 500, 100);  // the two spaces' handles
        }
    }

    private void touch(View view, int action, float y) {
        MotionEvent event = MotionEvent.obtain(0, 0, action, 470, y, 0);
        view.dispatchTouchEvent(event);
        event.recycle();
    }

    private void useLbCoreDropRule() {
        doAnswer(
                        call -> {
                            int[] centres = call.getArgument(0);
                            int from = call.getArgument(1);
                            int pointer = call.getArgument(2);
                            int index = 0;
                            for (int i = 0; i < centres.length; i++) {
                                if (i != from && centres[i] < pointer) index++;
                            }
                            return index;
                        })
                .when(mStore)
                .dropIndex(any(), anyInt(), anyInt());
    }

    // Dragging a space's handle past the next row's middle moves it there and saves the order.
    @Test
    public void draggingAHandleReordersTheSpaces() {
        useLbCoreDropRule();
        layOutRows();
        View handle = handle(0);
        touch(handle, MotionEvent.ACTION_DOWN, 50);
        touch(handle, MotionEvent.ACTION_MOVE, 120);  // not past Work's middle (150)
        assertEquals(Arrays.asList("a", "b"), mSheet.shownOrder());
        touch(handle, MotionEvent.ACTION_MOVE, 160);
        assertEquals(Arrays.asList("b", "a"), mSheet.shownOrder());
        touch(handle, MotionEvent.ACTION_UP, 160);
        verify(mStore).move("a", 1);
        verify(mShell).spacesChanged();
    }

    // The finger reaches the handle through the list, as on a device: moving the dragged row must
    // not cancel the drag (taking a touched view out of its parent does), so lifting it saves.
    @Test
    public void aDragThroughTheListSavesTheOrder() {
        useLbCoreDropRule();
        layOutRows();
        touch(rows(), MotionEvent.ACTION_DOWN, 50);
        touch(rows(), MotionEvent.ACTION_MOVE, 160);
        assertEquals(Arrays.asList("b", "a"), mSheet.shownOrder());
        layOutRows();
        touch(rows(), MotionEvent.ACTION_MOVE, 170);
        touch(rows(), MotionEvent.ACTION_UP, 170);
        assertEquals(Arrays.asList("b", "a"), mSheet.shownOrder());
        verify(mStore).move("a", 1);
        verify(mShell).spacesChanged();
    }

    // A drag that ends where it began, or is cancelled, saves nothing and keeps the order.
    @Test
    public void aDragBackOrCancelledSavesNothing() {
        useLbCoreDropRule();
        layOutRows();
        View handle = handle(0);
        touch(handle, MotionEvent.ACTION_DOWN, 50);
        touch(handle, MotionEvent.ACTION_MOVE, 160);
        touch(handle, MotionEvent.ACTION_CANCEL, 160);
        assertEquals(Arrays.asList("a", "b"), mSheet.shownOrder());
        touch(handle, MotionEvent.ACTION_DOWN, 50);
        touch(handle, MotionEvent.ACTION_MOVE, 160);
        touch(handle, MotionEvent.ACTION_MOVE, 40);
        touch(handle, MotionEvent.ACTION_UP, 40);
        assertEquals(Arrays.asList("a", "b"), mSheet.shownOrder());
        verify(mStore, never()).move(any(), anyInt());
        verify(mShell, never()).spacesChanged();
    }

    // One space has no handle: there is nothing to reorder.
    @Test
    public void oneSpaceHasNoHandle() {
        doReturn(new ArrayList<>(Arrays.asList(new Space("a", "Personal", "🏠", 220, "Default"))))
                .when(mShell)
                .spaces();
        mSheet = new SpacesSheet(mActivity, mShell, mSheets, mDialogs);
        assertEquals(2, ((ViewGroup) rows().getChildAt(0)).getChildCount());
    }

    @Test
    public void tappingASpaceHidesTheSheetAndSwitches() {
        mSheet.show();
        verify(mSheets).requestShowContent(mSheet, true);
        rows().getChildAt(1).performClick();
        verify(mSheets).hideContent(mSheet, true);
        verify(mShell).showSpace("b");
    }

    // The user opens it: it shows over a sheet Chromium opened by itself (a tip), as a modal sheet
    // that stays until dismissed.
    @Test
    public void itIsAUserInitiatedModalSheet() {
        BottomSheetType type = mSheet.getSheetType();
        assertTrue(type.isUserInitiated());
        assertTrue(type.isModal());
        assertFalse(type.isSuppressible());
        assertTrue(type.canSupersede(BottomSheetType.Type.IPH));
    }

    // The shell shows their page, or a new incognito tab if there are none (Home).
    @Test
    public void incognitoOpensTheIncognitoTabs() {
        rows().getChildAt(2).performClick();
        verify(mShell).openIncognitoTabs();
    }

    @Test
    public void newSpaceOpensTheDialog() {
        rows().getChildAt(3).performClick();
        verify(mDialogs).showDialog(any(), anyInt());
    }

    // A space's options have its profile: every profile, its own ticked; picking one moves it.
    @Test
    public void aSpaceMovesToAnotherProfileFromItsOptions() {
        rows().getChildAt(1).performLongClick();
        PopupMenu popup = ShadowPopupMenu.getLatestPopupMenu();
        MenuItem profileItem = null;
        for (int i = 0; i < popup.getMenu().size(); i++) {
            MenuItem item = popup.getMenu().getItem(i);
            if (item.getTitle().toString().equals(mActivity.getString(R.string.lb_profile))) {
                profileItem = item;
            }
        }
        SubMenu profiles = profileItem.getSubMenu();
        assertEquals("✓ Personal", profiles.getItem(0).getTitle().toString());
        assertEquals("Work", profiles.getItem(1).getTitle().toString());
        assertEquals(
                mActivity.getString(R.string.lb_new_profile),
                profiles.getItem(2).getTitle().toString());
        profiles.performIdentifierAction(profiles.getItem(1).getItemId(), 0);
        verify(mShell).moveSpaceToProfile("b", "Profile 1");
    }

    private MenuItem option(PopupMenu popup, int title) {
        for (int i = 0; i < popup.getMenu().size(); i++) {
            MenuItem item = popup.getMenu().getItem(i);
            if (item.getTitle().toString().equals(mActivity.getString(title))) return item;
        }
        return null;
    }

    // A colour's name is led by a swatch of the colour itself.
    @Test
    public void aColourIsShownAsItself() {
        doReturn(0xFF3366CC).when(mStore).tint(220);
        CharSequence label = SpacesSheet.colourLabel("Blue", 220);
        assertEquals("●  Blue", label.toString());
        android.text.style.ForegroundColorSpan[] spans =
                ((android.text.Spanned) label)
                        .getSpans(0, 1, android.text.style.ForegroundColorSpan.class);
        assertEquals(1, spans.length);
        assertEquals(0xFF3366CC, spans[0].getForegroundColor());
    }

    // A new colour redraws the space button and the sidebar in every window, as a rename does.
    @Test
    public void aNewColourRedrawsEveryWindow() {
        doReturn(new String[] {"Blue"}).when(mStore).colourNames();
        doReturn(new int[] {220}).when(mStore).colourHues();
        mSheet = new SpacesSheet(mActivity, mShell, mSheets, mDialogs);
        rows().getChildAt(1).performLongClick();
        SubMenu colours = option(ShadowPopupMenu.getLatestPopupMenu(), R.string.lb_space_colour)
                .getSubMenu();
        colours.performIdentifierAction(colours.getItem(0).getItemId(), 0);
        verify(mStore).setHue("b", 220);
        verify(mShell).spacesChanged();
    }

    // Delete is offered only when the shell can move every window off the space.
    @Test
    public void deleteIsOfferedOnlyWhenTheShellCanDeleteTheSpace() {
        rows().getChildAt(1).performLongClick();
        assertNull(option(ShadowPopupMenu.getLatestPopupMenu(), R.string.lb_delete_space));
        doReturn(true).when(mShell).canDeleteSpace("b");
        mSheet = new SpacesSheet(mActivity, mShell, mSheets, mDialogs);
        rows().getChildAt(1).performLongClick();
        MenuItem delete = option(ShadowPopupMenu.getLatestPopupMenu(), R.string.lb_delete_space);
        assertNotNull(delete);
        ShadowPopupMenu.getLatestPopupMenu().getMenu().performIdentifierAction(delete.getItemId(), 0);
        // It asks first: nothing is deleted until the question's Delete is tapped.
        verify(mShell, never()).deleteSpace(any());
        ArgumentCaptor<PropertyModel> asked = ArgumentCaptor.forClass(PropertyModel.class);
        verify(mDialogs).showDialog(asked.capture(), anyInt());
        assertEquals(
                mActivity.getString(R.string.lb_delete_space_title, "Work"),
                asked.getValue().get(ModalDialogProperties.TITLE));
        assertEquals(
                mActivity.getString(R.string.lb_delete),
                asked.getValue().get(ModalDialogProperties.POSITIVE_BUTTON_TEXT));
        asked.getValue()
                .get(ModalDialogProperties.CONTROLLER)
                .onClick(asked.getValue(), ModalDialogProperties.ButtonType.POSITIVE);
        verify(mShell).deleteSpace("b");
    }

    // A space moves to a new profile once that profile is made, not before (its window needs
    // it loaded), and not at all if making it failed.
    @Test
    @SuppressWarnings("unchecked")
    public void aSpaceMovesToANewProfileOnceItIsMade() {
        rows().getChildAt(1).performLongClick();
        SubMenu profiles = option(ShadowPopupMenu.getLatestPopupMenu(), R.string.lb_profile)
                .getSubMenu();
        doReturn("Profile 2").when(mProfiles).create(eq("Clients"), any());
        profiles.performIdentifierAction(profiles.getItem(2).getItemId(), 0);
        ArgumentCaptor<PropertyModel> dialog = ArgumentCaptor.forClass(PropertyModel.class);
        verify(mDialogs).showDialog(dialog.capture(), anyInt());
        PropertyModel model = dialog.getValue();
        ViewGroup frame = (ViewGroup) model.get(ModalDialogProperties.CUSTOM_VIEW);
        ((EditText) frame.getChildAt(0)).setText("Clients");
        model.get(ModalDialogProperties.CONTROLLER)
                .onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        ArgumentCaptor<Callback<Profile>> ready = ArgumentCaptor.forClass(Callback.class);
        verify(mProfiles).create(eq("Clients"), ready.capture());
        verify(mShell, never()).moveSpaceToProfile(any(), any());
        ready.getValue().onResult(null);
        verify(mShell, never()).moveSpaceToProfile(any(), any());
        ready.getValue().onResult(mock(Profile.class));
        verify(mShell).moveSpaceToProfile("b", "Profile 2");
    }

    // A space's "New profile…" offers the next profile name, counting the profiles by their names.
    @Test
    public void aNewProfileIsOfferedTheNextProfileName() {
        doReturn("Profile 3").when(mStore).nextProfileName(new String[] {"Personal", "Work"});
        rows().getChildAt(1).performLongClick();
        SubMenu profiles = option(ShadowPopupMenu.getLatestPopupMenu(), R.string.lb_profile)
                .getSubMenu();
        profiles.performIdentifierAction(profiles.getItem(2).getItemId(), 0);
        ArgumentCaptor<PropertyModel> dialog = ArgumentCaptor.forClass(PropertyModel.class);
        verify(mDialogs).showDialog(dialog.capture(), anyInt());
        ViewGroup frame = (ViewGroup) dialog.getValue().get(ModalDialogProperties.CUSTOM_VIEW);
        assertEquals("Profile 3", ((EditText) frame.getChildAt(0)).getText().toString());
        assertArrayEquals(
                new String[] {"Personal", "Work"},
                SpacesSheet.profileNames(Profiles.list()));
    }

    // A new profile's name made only of Unicode spaces counts as empty, as on the desktop.
    @Test
    public void aNewProfileNameOfOnlyUnicodeSpacesIsRefused() {
        rows().getChildAt(1).performLongClick();
        SubMenu profiles = option(ShadowPopupMenu.getLatestPopupMenu(), R.string.lb_profile)
                .getSubMenu();
        profiles.performIdentifierAction(profiles.getItem(2).getItemId(), 0);
        ArgumentCaptor<PropertyModel> dialog = ArgumentCaptor.forClass(PropertyModel.class);
        verify(mDialogs).showDialog(dialog.capture(), anyInt());
        PropertyModel model = dialog.getValue();
        ViewGroup frame = (ViewGroup) model.get(ModalDialogProperties.CUSTOM_VIEW);
        ((EditText) frame.getChildAt(0)).setText("\u3000\u3000");
        model.get(ModalDialogProperties.CONTROLLER)
                .onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        verify(mProfiles, never()).create(any(), any());
    }
}
