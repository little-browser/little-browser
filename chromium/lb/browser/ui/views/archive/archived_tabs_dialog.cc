// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/archive/archived_tabs_dialog.h"

#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "base/command_line.h"
#include "base/functional/bind.h"
#include "base/i18n/time_formatting.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_split.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/cancelable_task_tracker.h"
#include "base/time/time.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/favicon/favicon_service_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/web_contents.h"
#include "components/favicon/core/favicon_service.h"
#include "components/favicon_base/favicon_types.h"
#include "components/keyed_service/core/service_access_type.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/pref_service.h"
#include "components/vector_icons/vector_icons.h"
#include "lb/browser/demo/demo_log.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/archive_rules.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/ui/lb_ui_snapshot.h"
#include "lb/browser/ui/views/browser_modal_dialog.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "ui/base/metadata/metadata_header_macros.h"
#include "ui/base/models/image_model.h"
#include "ui/base/metadata/metadata_impl_macros.h"
#include "ui/base/mojom/dialog_button.mojom.h"
#include "ui/base/mojom/ui_base_types.mojom-shared.h"
#include "ui/color/color_id.h"
#include "ui/gfx/font.h"
#include "ui/gfx/geometry/insets.h"
#include "ui/views/background.h"
#include "ui/views/controls/button/button.h"
#include "ui/views/controls/button/image_button.h"
#include "ui/views/controls/button/image_button_factory.h"
#include "ui/views/controls/button/md_text_button.h"
#include "ui/views/controls/button/radio_button.h"
#include "ui/views/controls/image_view.h"
#include "ui/views/controls/label.h"
#include "ui/views/controls/scroll_view.h"
#include "ui/views/layout/box_layout.h"
#include "ui/views/style/typography.h"
#include "ui/views/accessibility/view_accessibility.h"
#include "ui/views/view_class_properties.h"
#include "ui/views/widget/widget.h"

namespace lb {

namespace {

constexpr int kWidth = 420;
constexpr int kIconSize = 16;

PrefService* LocalState() {
  return g_browser_process->local_state();
}

// The heading of the archive's tabs archived `days_ago` days before today.
std::u16string DayHeading(int days_ago, base::Time archived) {
  if (days_ago == 0) {
    return u"Today";
  }
  if (days_ago == 1) {
    return u"Yesterday";
  }
  return base::TimeFormatFriendlyDate(archived);
}

// A row: a tab, or a group's tabs archived together. Clicking it restores them; ✕ removes them.
class ArchiveRowView : public views::Button {
  METADATA_HEADER(ArchiveRowView, views::Button)

 public:
  ArchiveRowView(Profile* profile,
                 const std::vector<ArchivedTab>& tabs,
                 const std::u16string& space_name,
                 base::RepeatingClosure restore,
                 base::RepeatingClosure remove)
      : views::Button(std::move(restore)) {
    const ArchivedTab& first = tabs.front();
    const bool group = !first.group_id.empty();
    title_ = group ? (first.group_title.empty() ? u"Group" : first.group_title) +
                         u" · " + base::NumberToString16(tabs.size()) +
                         (tabs.size() == 1 ? u" tab" : u" tabs")
                   : first.DisplayTitle();
    SetAccessibleName(title_);
    auto* layout = SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal, gfx::Insets::VH(6, 8), 10));
    layout->set_cross_axis_alignment(views::BoxLayout::CrossAxisAlignment::kCenter);
    icon_ = AddChildView(std::make_unique<views::ImageView>());
    icon_->SetImageSize(gfx::Size(kIconSize, kIconSize));
    icon_->SetPreferredSize(gfx::Size(kIconSize, kIconSize));
    icon_->SetCanProcessEventsWithinSubtree(false);
    // A globe until the page's own icon is found (none if it was never stored).
    icon_->SetImage(
        ui::ImageModel::FromVectorIcon(vector_icons::kGlobeIcon, ui::kColorIcon, kIconSize));
    auto* text = AddChildView(std::make_unique<views::View>());
    text->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 1));
    text->SetCanProcessEventsWithinSubtree(false);
    layout->SetFlexForView(text, 1);
    auto* title = text->AddChildView(std::make_unique<views::Label>(title_));
    title->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    title->SetElideBehavior(gfx::ELIDE_TAIL);
    std::u16string where = group ? first.DisplayTitle() : base::UTF8ToUTF16(first.url.host());
    if (!space_name.empty()) {
      where += u" · " + space_name;
    }
    auto* subtitle = text->AddChildView(std::make_unique<views::Label>(
        where, views::style::CONTEXT_LABEL, views::style::STYLE_SECONDARY));
    subtitle->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    subtitle->SetElideBehavior(gfx::ELIDE_TAIL);
    auto* close = AddChildView(views::CreateVectorImageButtonWithNativeTheme(
        std::move(remove), vector_icons::kCloseIcon, kIconSize));
    close->SetTooltipText(u"Remove from archive");
    close->GetViewAccessibility().SetName(u"Remove " + title_ + u" from archive");
    if (favicon::FaviconService* favicons =
            FaviconServiceFactory::GetForProfile(profile, ServiceAccessType::EXPLICIT_ACCESS)) {
      favicons->GetFaviconImageForPageURL(
          first.url,
          base::BindOnce(&ArchiveRowView::SetFavicon, weak_factory_.GetWeakPtr()), &tracker_);
    }
  }

  const std::u16string& title() const { return title_; }

 private:
  void SetFavicon(const favicon_base::FaviconImageResult& result) {
    if (!result.image.IsEmpty()) {
      icon_->SetImage(ui::ImageModel::FromImage(result.image));
    }
  }

  std::u16string title_;
  raw_ptr<views::ImageView> icon_ = nullptr;
  base::CancelableTaskTracker tracker_;
  base::WeakPtrFactory<ArchiveRowView> weak_factory_{this};
};

BEGIN_METADATA(ArchiveRowView)
END_METADATA

class ArchivedTabsDialog;
ArchivedTabsDialog*& OpenDialog() {
  static ArchivedTabsDialog* dialog = nullptr;
  return dialog;
}

class ArchivedTabsDialog : public BrowserModalDialog {
 public:
  explicit ArchivedTabsDialog(BrowserWindowInterface* browser) : browser_(browser) {
    OpenDialog() = this;
    SetTitle(u"Archived tabs");
    SetModalType(ui::mojom::ModalType::kWindow);
    SetShowCloseButton(true);
    SetButtons(static_cast<int>(ui::mojom::DialogButton::kOk));
    SetButtonLabel(ui::mojom::DialogButton::kOk, u"Done");
    set_margins(gfx::Insets::TLBR(4, 12, 12, 12));
    set_fixed_width(kWidth);
    auto clear = std::make_unique<views::MdTextButton>(
        base::BindRepeating(&ArchivedTabsDialog::Clear, base::Unretained(this)),
        u"Clear archive");
    clear_ = clear.get();
    SetExtraView(std::move(clear));
    auto scroll = std::make_unique<views::ScrollView>();
    scroll->ClipHeightTo(0, 440);
    scroll->SetHorizontalScrollBarMode(views::ScrollView::ScrollBarMode::kDisabled);
    list_ = scroll->SetContents(std::make_unique<views::View>());
    list_->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 0));
    SetContentsView(std::move(scroll));
    registrar_.Init(LocalState());
    registrar_.Add(kArchivePref, base::BindRepeating(&ArchivedTabsDialog::Rebuild,
                                                     base::Unretained(this)));
    Rebuild();
  }

  ~ArchivedTabsDialog() override {
    if (OpenDialog() == this) {
      OpenDialog() = nullptr;
    }
  }

  std::u16string RowsForDemo() const {
    std::u16string rows;
    for (const ArchiveRowView* row : rows_) {
      rows += (rows.empty() ? u"" : u" | ") + row->title();
    }
    return rows;
  }

  bool ClickForDemo(size_t row) {
    if (row >= row_ids_.size()) {
      return false;
    }
    Restore(row_ids_[row]);
    return true;
  }

 private:
  void Rebuild() {
    list_->RemoveAllChildViews();
    rows_.clear();
    row_ids_.clear();
    const base::Time now = base::Time::Now();
    std::vector<Space> spaces = ReadSpacesWithProfiles(*LocalState());
    // This window's profile's tabs: another profile's would restore into this window.
    const std::string profile =
        browser_->GetProfile()->GetOriginalProfile()->GetBaseName().AsUTF8Unsafe();
    const std::vector<ArchivedTab> archive =
        ArchiveOfProfile(ReadArchive(*LocalState(), now), spaces, profile);
    clear_->SetEnabled(!archive.empty());
    if (archive.empty()) {
      auto* empty = list_->AddChildView(std::make_unique<views::Label>(
          u"No archived tabs. Today tabs you haven't used for a while come here, and stay for "
          u"30 days."));
      empty->SetMultiLine(true);
      empty->SetHorizontalAlignment(gfx::ALIGN_LEFT);
      empty->SetProperty(views::kMarginsKey, gfx::Insets::VH(12, 8));
    }
    int day = -1;
    for (const ArchiveRow& row : ArchiveRows(archive, now)) {
      const ArchivedTab& first = archive[row.tabs.front()];
      if (row.days_ago != day) {
        day = row.days_ago;
        auto* heading = list_->AddChildView(std::make_unique<views::Label>(
            DayHeading(day, first.archived), views::style::CONTEXT_LABEL,
            views::style::STYLE_EMPHASIZED));
        heading->SetHorizontalAlignment(gfx::ALIGN_LEFT);
        heading->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(10, 8, 2, 8));
      }
      std::vector<ArchivedTab> tabs;
      std::vector<std::string> ids;
      for (size_t i : row.tabs) {
        tabs.push_back(archive[i]);
        ids.push_back(archive[i].id);
      }
      const auto space = std::ranges::find(spaces, first.space, &Space::id);
      rows_.push_back(list_->AddChildView(std::make_unique<ArchiveRowView>(
          browser_->GetProfile(), tabs,
          space == spaces.end() ? std::u16string() : base::UTF8ToUTF16(space->name),
          base::BindRepeating(&ArchivedTabsDialog::Restore, base::Unretained(this), ids),
          base::BindRepeating(&RemoveFromArchive, std::ref(*LocalState()), ids))));
      row_ids_.push_back(std::move(ids));
    }
    if (views::Widget* widget = GetWidget()) {
      widget->SetSize(widget->non_client_view()->GetPreferredSize());
    }
  }

  void Restore(const std::vector<std::string>& ids) {
    if (SidebarController* controller = SidebarController::FromBrowser(browser_)) {
      controller->RestoreArchived(ids);
    }
    if (views::Widget* widget = GetWidget()) {
      widget->Close();
    }
  }

  // Empties this window's list: another profile's archived tabs stay.
  void Clear() {
    std::vector<std::string> ids;
    for (const std::vector<std::string>& row : row_ids_) {
      ids.insert(ids.end(), row.begin(), row.end());
    }
    RemoveFromArchive(*LocalState(), ids);
  }

  raw_ptr<BrowserWindowInterface> browser_;
  raw_ptr<views::View> list_ = nullptr;
  raw_ptr<views::MdTextButton> clear_ = nullptr;
  std::vector<raw_ptr<ArchiveRowView>> rows_;
  std::vector<std::vector<std::string>> row_ids_;
  PrefChangeRegistrar registrar_;
};

// First run's question. It can't be skipped: there is only Use this, and Escape uses the choice
// shown too (it opens on the setting's value).
class AutoArchiveChoiceDialog : public BrowserModalDialog {
 public:
  explicit AutoArchiveChoiceDialog(base::OnceClosure done) : done_(std::move(done)) {
    SetTitle(u"Tidy up unused tabs?");
    SetModalType(ui::mojom::ModalType::kWindow);
    SetShowCloseButton(false);
    SetButtons(static_cast<int>(ui::mojom::DialogButton::kOk));
    SetButtonLabel(ui::mojom::DialogButton::kOk, u"Use this");
    SetAcceptCallback(base::BindOnce(&AutoArchiveChoiceDialog::Choose, base::Unretained(this)));
    SetCancelCallback(base::BindOnce(&AutoArchiveChoiceDialog::Choose, base::Unretained(this)));
    SetCloseCallback(base::BindOnce(&AutoArchiveChoiceDialog::Choose, base::Unretained(this)));
    set_margins(gfx::Insets::TLBR(8, 20, 16, 20));
    set_fixed_width(380);
    auto contents = std::make_unique<views::View>();
    contents->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 6));
    auto* intro = contents->AddChildView(std::make_unique<views::Label>(
        u"Tabs you haven't used for a while can move to the archive, where they stay for 30 days "
        u"and come back with a click. Pinned tabs never do. You can change this any time in "
        u"Settings."));
    intro->SetMultiLine(true);
    intro->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    intro->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(0, 0, 8, 0));
    const AutoArchive current = GetAutoArchive(*LocalState());
    for (const auto& [setting, label] : Choices()) {
      auto* radio = contents->AddChildView(std::make_unique<views::RadioButton>(label, 1));
      radio->SetChecked(setting == current);
      radios_.push_back(radio);
    }
    SetContentsView(std::move(contents));
  }

  ~AutoArchiveChoiceDialog() override {
    if (done_) {
      std::move(done_).Run();
    }
  }

  static const std::vector<std::pair<AutoArchive, std::u16string>>& Choices() {
    static const base::NoDestructor<std::vector<std::pair<AutoArchive, std::u16string>>> choices(
        {{AutoArchive::kDay, u"After 24 hours"},
         {AutoArchive::kWeek, u"After 7 days"},
         {AutoArchive::kMonth, u"After 30 days"},
         {AutoArchive::kNever, u"Never"}});
    return *choices;
  }

  // The archive demo: picks choice `index`, as a click does.
  void PickForDemo(size_t index) { radios_[index]->SetChecked(true); }

 private:
  void Choose() {
    for (size_t i = 0; i < radios_.size(); ++i) {
      if (radios_[i]->GetChecked()) {
        SetAutoArchive(*LocalState(), Choices()[i].first);
      }
    }
  }

  base::OnceClosure done_;
  std::vector<raw_ptr<views::RadioButton>> radios_;
};

}  // namespace

void ShowArchivedTabs(BrowserWindowInterface* browser) {
  if (!browser || browser->GetProfile()->IsOffTheRecord()) {
    return;
  }
  if (ArchivedTabsDialog* open = OpenDialog()) {
    if (views::Widget* widget = open->GetWidget()) {
      widget->Activate();
      return;
    }
  }
  VLOG(1) << "lb: archived tabs shown";
  BrowserModalDialog::Show(std::make_unique<ArchivedTabsDialog>(browser), browser);
}

std::u16string ArchivedTabsRowsForDemo() {
  return OpenDialog() ? OpenDialog()->RowsForDemo() : std::u16string();
}

bool ClickArchivedRowForDemo(size_t row) {
  return OpenDialog() && OpenDialog()->ClickForDemo(row);
}

void MaybeShowAutoArchiveChoice(BrowserWindowInterface* browser, base::OnceClosure done) {
  if (!ShouldAskAutoArchive(*LocalState(), browser->GetProfile()->IsOffTheRecord()) ||
      !CanAskFirstRunQuestionIn(browser)) {
    std::move(done).Run();
    return;
  }
  MarkAutoArchiveAsked(*LocalState());
  VLOG(1) << "lb: auto-archive choice shown";
  BrowserModalDialog::Show(std::make_unique<AutoArchiveChoiceDialog>(std::move(done)), browser);
}

namespace {

constexpr char kDemoMode[] = "archive";
constexpr char kDemoSpace[] = "lb-archive-demo";

// The pages in `browser`'s tab strip, by URL, with whether each is in a group.
std::map<std::string, bool> DemoStripPages(BrowserWindowInterface* browser) {
  std::map<std::string, bool> pages;
  for (tabs::TabInterface* tab : *browser->GetTabStripModel()) {
    pages[tab->GetContents()->GetVisibleURL().spec()] = tab->GetGroup().has_value();
  }
  return pages;
}

bool InGroup(const std::map<std::string, bool>& pages, const std::string& url) {
  const auto it = pages.find(url);
  return it != pages.end() && it->second;
}

void FinishArchiveDemo(base::WeakPtr<BrowserWindowInterface> browser, DemoChecks checks) {
  PrefService& local_state = *g_browser_process->local_state();
  if (browser) {
    SidebarController* controller = SidebarController::FromBrowser(browser.get());
    const std::map<std::string, bool> pages = DemoStripPages(browser.get());
    const bool restored = InGroup(pages, "https://example.com/trip1") &&
                          InGroup(pages, "https://example.com/trip2");
    checks.Check(restored, "group_restored");
    checks.Expect(restored, "the group came back whole");
    const size_t left = ReadArchive(local_state, base::Time::Now()).size();
    checks.detail += " archive_after_restore=" + base::NumberToString(left);
    checks.Expect(left == 2, "two left in the archive");
    controller->ArchiveUnusedTabs();
    const bool kept = DemoStripPages(browser.get()).contains("https://example.com/trip1");
    checks.Check(kept, "restored_kept");
    checks.Expect(kept, "a restored tab is kept");
  } else {
    checks.Expect(false, "the window went away");
  }
  // First run's question: only Use this, and Escape (Cancel) uses the choice shown too.
  {
    auto question = std::make_unique<AutoArchiveChoiceDialog>(base::DoNothing());
    const bool only_use_this =
        question->buttons() == static_cast<int>(ui::mojom::DialogButton::kOk);
    checks.Check(only_use_this, "question_only_use_this");
    checks.Expect(only_use_this, "the question has only Use this");
    question->PickForDemo(2);
    question->Cancel();
    const bool escape_uses = GetAutoArchive(local_state) == AutoArchive::kMonth;
    checks.Check(escape_uses, "question_escape_uses_choice");
    checks.Expect(escape_uses, "Escape uses the choice shown");
    SetAutoArchive(local_state, AutoArchive::kWeek);
  }
  ClearArchive(local_state);
  RemoveSpace(local_state, kDemoSpace);
  ReportDemo(kDemoMode, checks.ok, checks.detail);
}

void ClickTripRow(base::WeakPtr<BrowserWindowInterface> browser, DemoChecks checks) {
  const std::u16string rows = ArchivedTabsRowsForDemo();
  checks.detail += " rows=\"" + base::UTF16ToUTF8(rows) + "\"";
  const std::vector<std::u16string> titles =
      base::SplitStringUsingSubstr(rows, u" | ", base::KEEP_WHITESPACE, base::SPLIT_WANT_NONEMPTY);
  checks.Expect(titles.size() == 3, "three rows");
  size_t trip = titles.size();
  for (size_t i = 0; i < titles.size(); ++i) {
    if (titles[i] == u"Trip · 2 tabs") {
      trip = i;
    }
  }
  checks.Expect(trip < titles.size(), "the group is one row");
  checks.Expect(trip < titles.size() && ClickArchivedRowForDemo(trip), "row clicked");
  PostDemoTask(base::BindOnce(
                   [](base::WeakPtr<BrowserWindowInterface> browser, DemoChecks checks) {
                     checks.Expect(ArchivedTabsRowsForDemo().empty(), "the list closed");
                     FinishArchiveDemo(browser, std::move(checks));
                   },
                   browser, std::move(checks)),
               base::Milliseconds(500));
}

void ArchiveAndList(base::WeakPtr<BrowserWindowInterface> browser, DemoChecks checks) {
  if (!browser) {
    ReportDemo(kDemoMode, false, "the window went away");
    return;
  }
  PrefService& local_state = *g_browser_process->local_state();
  SidebarController::FromBrowser(browser.get())->ArchiveUnusedTabs();
  const std::map<std::string, bool> pages = DemoStripPages(browser.get());
  const bool old_gone = !pages.contains("https://example.com/old");
  const bool group_gone = !pages.contains("https://example.com/trip1") &&
                          !pages.contains("https://example.com/trip2");
  const bool fresh_kept = pages.contains("https://example.com/fresh");
  checks.Check(old_gone, "old_gone");
  checks.Check(group_gone, "group_gone");
  checks.Check(fresh_kept, "fresh_kept");
  checks.Expect(old_gone && group_gone && fresh_kept, "the strip after archiving");
  const std::vector<SavedTab> parked = ReadSpaceTabs(local_state, kDemoSpace);
  const bool parked_ok = parked.size() == 1 && parked[0].pinned;
  checks.Check(parked_ok, "saved_space_archived");
  checks.Expect(parked_ok, "the saved space keeps only its pinned tab");
  const size_t archived = ReadArchive(local_state, base::Time::Now()).size();
  checks.detail += " archived=" + base::NumberToString(archived);
  checks.Expect(archived == 4, "four archived");
  ShowArchivedTabs(browser.get());
  // --lb-ui-snapshot-archive=<png> captures the list instead of going on.
  constexpr char kSnapshot[] = "lb-ui-snapshot-archive";
  if (base::CommandLine::ForCurrentProcess()->HasSwitch(kSnapshot)) {
    if (OpenDialog() && OpenDialog()->GetWidget()) {
      MaybeScheduleUiSnapshot(OpenDialog()->GetWidget(), kSnapshot);
    }
    return;
  }
  PostDemoTask(base::BindOnce(&ClickTripRow, browser, std::move(checks)),
               base::Milliseconds(500));
}

SavedTab DemoTab(const std::string& url, const std::u16string& title, base::Time used) {
  SavedTab tab;
  tab.url = GURL(url);
  tab.title = title;
  tab.last_used = used;
  return tab;
}

}  // namespace

void RunArchiveDemo(BrowserWindowInterface* browser) {
  PrefService& local_state = *g_browser_process->local_state();
  SidebarController* controller = SidebarController::FromBrowser(browser);
  if (!controller) {
    ReportDemo(kDemoMode, false, "no sidebar");
    return;
  }
  FailDemoAfter(kDemoMode, base::Seconds(20));
  ClearArchive(local_state);
  SetAutoArchive(local_state, AutoArchive::kWeek);
  const base::Time now = base::Time::Now();
  const base::Time old = now - base::Days(8);
  std::vector<SavedTab> tabs = {DemoTab("https://example.com/old", u"Old A", old),
                                DemoTab("https://example.com/trip1", u"Trip one", old),
                                DemoTab("https://example.com/trip2", u"Trip two", old),
                                DemoTab("https://example.com/fresh", u"Fresh", now - base::Days(1))};
  for (size_t i : {size_t{1}, size_t{2}}) {
    tabs[i].group_id = "lb-archive-demo-trip";
    tabs[i].group_title = u"Trip";
  }
  controller->AddTabsForDemo(tabs);
  // A space no window shows: its old today tab goes, its pinned tab stays.
  Space space;
  space.id = kDemoSpace;
  space.name = "Archive demo";
  space.icon = "📦";
  space.profile = browser->GetProfile()->GetBaseName().AsUTF8Unsafe();
  AppendSpace(local_state, space);
  SavedTab pinned = DemoTab("https://example.com/pinned", u"Pinned", old);
  pinned.pinned = true;
  WriteSpaceTabs(local_state, kDemoSpace,
                 {pinned, DemoTab("https://example.com/parked", u"Parked", old)});
  PostDemoTask(base::BindOnce(&ArchiveAndList, browser->GetWeakPtr(), DemoChecks()),
               base::Milliseconds(500));
}

}  // namespace lb
