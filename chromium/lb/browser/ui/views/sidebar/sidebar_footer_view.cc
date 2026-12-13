// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sidebar/sidebar_footer_view.h"

#include <algorithm>
#include <memory>
#include <utility>

#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/sequenced_task_runner.h"
#include "cc/paint/paint_flags.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/ui/browser_commands.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/split_tab_metrics.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/common/chrome_constants.h"
#include "components/split_tabs/split_tab_visual_data.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/web_contents.h"
#include "lb/browser/demo/demo_log.h"
#include "lb/browser/demo/demo_mouse.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/ui/views/archive/archived_tabs_dialog.h"
#include "lb/browser/ui/views/browser_modal_dialog.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/base/metadata/metadata_impl_macros.h"
#include "ui/base/models/image_model.h"
#include "ui/base/models/menu_separator_types.h"
#include "ui/base/mojom/menu_source_type.mojom-shared.h"
#include "ui/color/color_id.h"
#include "ui/events/event.h"
#include "ui/gfx/canvas.h"
#include "ui/gfx/geometry/insets.h"
#include "ui/gfx/image/canvas_image_source.h"
#include "ui/gfx/text_constants.h"
#include "ui/views/accessibility/view_accessibility.h"
#include "ui/views/background.h"
#include "ui/views/border.h"
#include "ui/views/controls/button/label_button.h"
#include "ui/views/controls/label.h"
#include "ui/views/controls/menu/menu_runner.h"
#include "ui/views/layout/box_layout.h"

namespace lb {

namespace {

constexpr int kButtonSize = 30;
constexpr float kRadius = 8.0f;
// Menu items. The "+" menu's tab actions use Chromium's own command ids (IDC_NEW_TAB and so on),
// which are all far above these.
constexpr int kCmdDeleteSpace = 1;
constexpr int kCmdRenameSpace = 2;
constexpr int kCmdIconBase = 100;
constexpr int kCmdColourBase = 200;
constexpr int kCmdNewSpace = 301;
constexpr int kCmdArchivedTabs = 302;

// UI strings.
constexpr char16_t kNewButtonText[] = u"+";
constexpr char16_t kNewButtonName[] = u"New tab, space, split view or tab group";
constexpr char16_t kNewSpace[] = u"New Space";
constexpr char16_t kNewTab[] = u"New Tab";
constexpr char16_t kNewSplitView[] = u"New Split View";
constexpr char16_t kNewTabGroup[] = u"New Tab Group";
constexpr char16_t kRenameSpace[] = u"Rename…";
constexpr char16_t kArchivedTabs[] = u"Archived Tabs…";
constexpr char16_t kSpaceIcon[] = u"Icon";
constexpr char16_t kSpaceColour[] = u"Colour";
constexpr char16_t kDeleteSpaceText[] =
    u"Its tabs close, pinned ones included, in every window. This can’t be undone.";
constexpr char16_t kDelete[] = u"Delete";
constexpr char16_t kCancel[] = u"Cancel";
std::u16string DeleteSpaceLabel(const std::u16string& name) {
  return u"Delete “" + name + u"”";
}
std::u16string DeleteSpaceTitle(const std::u16string& name) {
  return DeleteSpaceLabel(name) + u"?";
}
std::u16string SpaceButtonName(const std::u16string& name, const std::u16string& profile_name) {
  return name + u" (" + profile_name + u")";
}

void StyleButton(views::LabelButton* button, const std::u16string& name) {
  button->SetHorizontalAlignment(gfx::ALIGN_CENTER);
  button->SetMinSize(gfx::Size(kButtonSize, kButtonSize));
  button->SetMaxSize(gfx::Size(kButtonSize, kButtonSize));
  button->SetBorder(nullptr);
  button->SetEnabledTextColors(ui::kColorSysOnSurfaceSubtle);
  // The sidebar draws on a layer that isn't opaque (the space's tint shows through), where Views
  // allows no subpixel text.
  button->SetTextSubpixelRenderingEnabled(false);
  button->SetTooltipText(name);
  button->GetViewAccessibility().SetName(name);
}

std::unique_ptr<views::LabelButton> MakeButton(std::u16string text,
                                               std::u16string name,
                                               views::Button::PressedCallback cb) {
  auto button = std::make_unique<views::LabelButton>(std::move(cb), std::move(text));
  StyleButton(button.get(), name);
  return button;
}

// A space colour's swatch for the Colour menu: a filled circle of its tint (the sidebar's colour).
class SwatchSource : public gfx::CanvasImageSource {
 public:
  explicit SwatchSource(SkColor colour)
      : gfx::CanvasImageSource(gfx::Size(kSwatchSize, kSwatchSize)), colour_(colour) {}

  void Draw(gfx::Canvas* canvas) override {
    cc::PaintFlags flags;
    flags.setAntiAlias(true);
    flags.setColor(colour_);
    canvas->DrawCircle(gfx::PointF(kSwatchSize / 2.0f, kSwatchSize / 2.0f), kSwatchSize / 2.0f - 1,
                       flags);
  }

 private:
  static constexpr int kSwatchSize = 16;
  SkColor colour_;
};

ui::ImageModel SwatchImage(int hue) {
  return ui::ImageModel::FromImageSkia(
      gfx::CanvasImageSource::MakeImageSkia<SwatchSource>(SpaceTint(hue)));
}

// A space's button, which can be dragged along the footer to reorder the spaces.
class SpaceButton : public views::LabelButton {
  METADATA_HEADER(SpaceButton, views::LabelButton)

 public:
  SpaceButton(SidebarFooterView* footer, PressedCallback callback, std::u16string text)
      : views::LabelButton(std::move(callback), std::move(text)), footer_(footer) {}

  bool OnMousePressed(const ui::MouseEvent& event) override {
    footer_->OnSpacePressed(this, event);
    return views::LabelButton::OnMousePressed(event);
  }
  bool OnMouseDragged(const ui::MouseEvent& event) override {
    if (footer_->OnSpaceDragged(this, event)) {
      SetState(STATE_NORMAL);
      return true;
    }
    return views::LabelButton::OnMouseDragged(event);
  }
  void OnMouseReleased(const ui::MouseEvent& event) override {
    if (footer_->OnSpaceReleased(this)) {
      SetState(STATE_NORMAL);  // dropped: no click
      return;
    }
    views::LabelButton::OnMouseReleased(event);
  }
  void OnMouseCaptureLost() override {
    footer_->CancelSpaceDrag();
    views::LabelButton::OnMouseCaptureLost();
  }

 private:
  raw_ptr<SidebarFooterView> footer_;
};

BEGIN_METADATA(SpaceButton)
END_METADATA

// The question before a space is deleted: Delete deletes the space it was asked about, wherever it
// is in the order by then.
class DeleteSpaceDialog : public BrowserModalDialog {
 public:
  DeleteSpaceDialog(base::WeakPtr<SidebarController> controller,
                    std::string id,
                    const std::u16string& name)
      : controller_(std::move(controller)), id_(std::move(id)) {
    SetTitle(DeleteSpaceTitle(name));
    SetModalType(ui::mojom::ModalType::kWindow);
    SetShowCloseButton(false);
    SetButtonLabel(ui::mojom::DialogButton::kOk, kDelete);
    SetButtonLabel(ui::mojom::DialogButton::kCancel, kCancel);
    SetAcceptCallback(base::BindOnce(&DeleteSpaceDialog::Delete, base::Unretained(this)));
    auto text = std::make_unique<views::Label>(kDeleteSpaceText);
    text->SetMultiLine(true);
    text->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    SetContentsView(std::move(text));
    set_fixed_width(360);
  }

 private:
  void Delete() {
    if (!controller_) {
      return;
    }
    const auto spaces = controller_->GetSpaces();
    for (size_t i = 0; i < spaces.size(); ++i) {
      if (spaces[i].id == id_) {
        controller_->DeleteSpace(i);
        return;
      }
    }
  }

  base::WeakPtr<SidebarController> controller_;
  std::string id_;
};

}  // namespace

SidebarFooterView::SidebarFooterView(base::WeakPtr<SidebarController> controller)
    : controller_(std::move(controller)) {
  // [balance] [spaces, centred] [+]. The spaces take the room left and give it up first: when
  // they don't fit, the balance goes and the spaces line up from the start, clipped, so "+" stays.
  auto* layout = SetLayoutManager(std::make_unique<views::BoxLayout>(
      views::BoxLayout::Orientation::kHorizontal, gfx::Insets(), 0));
  balance_ = AddChildView(std::make_unique<views::View>());
  balance_->SetPreferredSize(gfx::Size(kButtonSize, kButtonSize));
  spaces_ = AddChildView(std::make_unique<views::View>());
  spaces_layout_ = spaces_->SetLayoutManager(std::make_unique<views::BoxLayout>(
      views::BoxLayout::Orientation::kHorizontal, gfx::Insets(), 4));
  spaces_layout_->set_main_axis_alignment(views::BoxLayout::MainAxisAlignment::kCenter);
  layout->SetFlexForView(spaces_, 1);
  new_button_ = AddChildView(
      MakeButton(kNewButtonText, kNewButtonName,
                 base::BindRepeating(&SidebarFooterView::ShowNewMenu, base::Unretained(this))));
  if (controller_) {
    controller_->AddObserver(this);
  }
  Rebuild();
}

SidebarFooterView::~SidebarFooterView() {
  if (controller_) {
    controller_->RemoveObserver(this);
  }
}

void SidebarFooterView::OnBoundsChanged(const gfx::Rect& previous_bounds) {
  // What fits depends on the width only.
  if (width() == 0 || width() == previous_bounds.width()) {
    return;
  }
  // Collapsed strip: only the active space.
  const bool compact = controller_ && IsSidebarCompact(controller_->browser(), width());
  if (compact != compact_) {
    compact_ = compact;
    Rebuild();
  } else {
    UpdateOverflow();
  }
}

void SidebarFooterView::UpdateOverflow() {
  const bool show_new = !compact_ && controller_;
  const bool overflow = show_new && spaces_->GetPreferredSize().width() + 2 * kButtonSize > width();
  balance_->SetVisible(show_new && !overflow);
  spaces_layout_->set_main_axis_alignment(overflow ? views::BoxLayout::MainAxisAlignment::kStart
                                                   : views::BoxLayout::MainAxisAlignment::kCenter);
}

void SidebarFooterView::OnSidebarModelChanged() {
  Rebuild();
}

void SidebarFooterView::Rebuild() {
  CancelSpaceDrag();
  spaces_->RemoveAllChildViews();
  new_button_->SetVisible(!compact_ && controller_);
  if (!controller_) {
    UpdateOverflow();
    return;
  }
  const auto spaces = controller_->GetSpaces();
  const size_t active = controller_->GetActiveIndex();
  for (size_t i = 0; i < spaces.size(); ++i) {
    std::u16string name = base::UTF8ToUTF16(spaces[i].name);
    if (spaces[i].profile != chrome::kInitialProfile && !spaces[i].profile_name.empty()) {
      name = SpaceButtonName(name, spaces[i].profile_name);
    }
    auto button = std::make_unique<SpaceButton>(
        this, base::BindRepeating(&SidebarController::SwitchTo, controller_, i),
        base::UTF8ToUTF16(spaces[i].icon));
    StyleButton(button.get(), name);
    if (i == active) {
      button->SetBackground(
          views::CreateRoundedRectBackground(ui::kColorSysOmniboxContainer, kRadius));
    }
    button->SetID(static_cast<int>(i) + 1);
    button->set_context_menu_controller(this);
    button->SetVisible(!compact_ || i == active);
    spaces_->AddChildView(std::move(button));
  }
  UpdateOverflow();
}

void SidebarFooterView::ShowNewMenu() {
  if (!controller_) {
    return;
  }
  context_index_ = -1;
  BrowserWindowInterface* browser = controller_->browser();
  menu_model_ = std::make_unique<ui::SimpleMenuModel>(this);
  // Spaces first, set apart from the tab actions below.
  if (!controller_->IsPrivate()) {
    menu_model_->AddItem(kCmdNewSpace, kNewSpace);
    menu_model_->AddSeparator(ui::NORMAL_SEPARATOR);
  }
  menu_model_->AddItem(IDC_NEW_TAB, kNewTab);
  // A split pairs the open page with a new tab, so it needs a page that isn't split already.
  const tabs::TabInterface* active = browser->GetTabStripModel()->GetActiveTab();
  if (active && !active->IsSplit() && active->GetContents() &&
      !IsBlankTabUrl(active->GetContents()->GetLastCommittedURL())) {
    menu_model_->AddItem(IDC_NEW_SPLIT_TAB, kNewSplitView);
  }
  menu_model_->AddItem(IDC_CREATE_NEW_TAB_GROUP, kNewTabGroup);
  menu_runner_ =
      std::make_unique<views::MenuRunner>(menu_model_.get(), views::MenuRunner::HAS_MNEMONICS);
  menu_runner_->RunMenuAt(GetWidget(), nullptr, new_button_->GetAnchorBoundsInScreen(),
                          views::MenuAnchorPosition::kBubbleTopRight,
                          ui::mojom::MenuSourceType::kNone);
}

bool SidebarFooterView::GetAcceleratorForCommandId(int command_id,
                                                   ui::Accelerator* accelerator) const {
  // The "+" menu's tab actions show Chromium's shortcuts.
  if (command_id != IDC_NEW_TAB && command_id != IDC_NEW_SPLIT_TAB &&
      command_id != IDC_CREATE_NEW_TAB_GROUP) {
    return false;
  }
  BrowserView* browser_view =
      controller_ ? BrowserView::GetBrowserViewForBrowser(controller_->browser()) : nullptr;
  return browser_view && browser_view->GetAcceleratorForCommandId(command_id, accelerator);
}

void SidebarFooterView::ShowContextMenuForViewImpl(views::View* source,
                                                   const gfx::Point& point,
                                                   ui::mojom::MenuSourceType source_type) {
  context_index_ = source->GetID() - 1;
  // Private windows have one space and nothing to change about it.
  if (context_index_ < 0 || !controller_ || controller_->IsPrivate()) {
    return;
  }
  const auto spaces = controller_->GetSpaces();
  const std::u16string name = base::UTF8ToUTF16(spaces[context_index_].name);
  icon_menu_ = std::make_unique<ui::SimpleMenuModel>(this);
  for (size_t i = 0; i < SpaceIcons().size(); ++i) {
    icon_menu_->AddItem(kCmdIconBase + static_cast<int>(i), base::UTF8ToUTF16(SpaceIcons()[i]));
  }
  colour_menu_ = std::make_unique<ui::SimpleMenuModel>(this);
  for (size_t i = 0; i < SpaceColours().size(); ++i) {
    // Each colour as itself, beside its name.
    colour_menu_->AddItemWithIcon(kCmdColourBase + static_cast<int>(i), SpaceColours()[i].name,
                                  SwatchImage(SpaceColours()[i].hue));
  }
  menu_model_ = std::make_unique<ui::SimpleMenuModel>(this);
  menu_model_->AddItem(kCmdRenameSpace, kRenameSpace);
  menu_model_->AddSubMenu(0, kSpaceIcon, icon_menu_.get());
  menu_model_->AddSubMenu(0, kSpaceColour, colour_menu_.get());
  menu_model_->AddSeparator(ui::NORMAL_SEPARATOR);
  menu_model_->AddItem(kCmdArchivedTabs, kArchivedTabs);
  if (controller_->CanDeleteSpace(context_index_)) {
    menu_model_->AddSeparator(ui::NORMAL_SEPARATOR);
    menu_model_->AddItem(kCmdDeleteSpace, DeleteSpaceLabel(name));
  }
  menu_runner_ =
      std::make_unique<views::MenuRunner>(menu_model_.get(), views::MenuRunner::CONTEXT_MENU);
  menu_runner_->RunMenuAt(GetWidget(), nullptr, gfx::Rect(point, gfx::Size()),
                          views::MenuAnchorPosition::kTopLeft, source_type);
}

void SidebarFooterView::ExecuteCommand(int command_id, int event_flags) {
  if (!controller_) {
    return;
  }
  BrowserWindowInterface* browser = controller_->browser();
  switch (command_id) {
    case IDC_NEW_TAB:
      chrome::ExecuteCommand(browser, IDC_NEW_TAB);
      return;
    case IDC_CREATE_NEW_TAB_GROUP:
      controller_->NewTabGroup();  // remembers the group's placeholder tab
      return;
    case kCmdNewSpace:
      controller_->NewSpace();
      return;
    case kCmdArchivedTabs:
      ShowArchivedTabs(browser);
      return;
    case IDC_NEW_SPLIT_TAB:
      chrome::NewSplitTab(browser, split_tabs::SplitTabLayout::kSideBySide,
                          split_tabs::SplitTabCreatedSource::kNewTabButton);
      return;
  }
  if (context_index_ < 0) {
    return;
  }
  const size_t index = static_cast<size_t>(context_index_);
  if (command_id == kCmdDeleteSpace) {
    ConfirmDeleteSpace(controller_.get(), index);
  } else if (command_id == kCmdRenameSpace) {
    controller_->StartRename(index);
  } else if (command_id >= kCmdColourBase &&
             command_id < kCmdColourBase + static_cast<int>(SpaceColours().size())) {
    controller_->SetSpaceHue(index, SpaceColours()[command_id - kCmdColourBase].hue);
  } else if (command_id >= kCmdIconBase &&
             command_id < kCmdIconBase + static_cast<int>(SpaceIcons().size())) {
    controller_->SetSpaceIcon(index, SpaceIcons()[command_id - kCmdIconBase]);
  }
}

void SidebarFooterView::OnSpacePressed(views::View* button, const ui::MouseEvent& event) {
  CancelSpaceDrag();
  // One space, the collapsed strip's one, or the private window's: nothing to reorder.
  if (!event.IsOnlyLeftMouseButton() || compact_ || !controller_ || controller_->IsPrivate() ||
      spaces_->children().size() < 2) {
    return;
  }
  drag_from_ = button->GetID() - 1;
  press_point_ = event.location();
  views::View::ConvertPointToTarget(button, spaces_, &press_point_);
}

bool SidebarFooterView::OnSpaceDragged(views::View* button, const ui::MouseEvent& event) {
  if (drag_from_ < 0) {
    return false;
  }
  gfx::Point point = event.location();
  views::View::ConvertPointToTarget(button, spaces_, &point);
  if (!dragging_ && !views::View::ExceededDragThreshold(point - press_point_)) {
    return false;
  }
  dragging_ = true;
  // In the row's own direction, as the buttons are laid out (mirrored in a right-to-left UI).
  std::vector<int> centres;
  for (const views::View* child : spaces_->children()) {
    centres.push_back(child->bounds().CenterPoint().x());
  }
  const std::optional<size_t> at = spaces_->GetIndexOf(button);
  if (!at) {
    return true;
  }
  const size_t to = SpaceDropIndex(centres, *at, spaces_->GetMirroredXInView(point.x()));
  if (to != *at) {
    spaces_->ReorderChildView(button, to);
    spaces_->InvalidateLayout();
  }
  return true;
}

bool SidebarFooterView::OnSpaceReleased(views::View* button) {
  const bool dropped = dragging_;
  const int from = drag_from_;
  const std::optional<size_t> to = spaces_->GetIndexOf(button);
  drag_from_ = -1;
  dragging_ = false;
  if (!dropped) {
    return false;
  }
  if (to && static_cast<int>(*to) != from && controller_) {
    // Moving the space rebuilds the row, this button included: after the button is done.
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(
                       [](base::WeakPtr<SidebarController> controller, size_t from, size_t to) {
                         if (controller) {
                           controller->MoveSpace(from, to);
                         }
                       },
                       controller_, static_cast<size_t>(from), *to));
  }
  return true;
}

void SidebarFooterView::CancelSpaceDrag() {
  const bool was_dragging = dragging_;
  drag_from_ = -1;
  dragging_ = false;
  if (was_dragging) {
    // Back in the spaces' order.
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&SidebarFooterView::Rebuild, weak_factory_.GetWeakPtr()));
  }
}

BEGIN_METADATA(SidebarFooterView)
END_METADATA

void ConfirmDeleteSpace(SidebarController* controller, size_t index) {
  if (!controller || !controller->CanDeleteSpace(index)) {
    return;
  }
  const Space space = controller->GetSpaces()[index];
  BrowserModalDialog::Show(std::make_unique<DeleteSpaceDialog>(controller->GetWeakPtr(), space.id,
                                                               base::UTF8ToUTF16(space.name)),
                           controller->browser());
}

namespace {

constexpr char kSpaceOrderMode[] = "space-order";
constexpr char kDemoSpaceB[] = "lb-demo-order-b";
constexpr char kDemoSpaceC[] = "lb-demo-order-c";

struct SpaceOrderRun {
  base::WeakPtr<BrowserWindowInterface> browser;
  std::string created;                // the space the demo made new
  std::string first;                  // the space the window showed, moved to the front
  std::vector<std::string> expected;  // the order the drag must leave
  gfx::Point pointer;
  int to_x = 0;
};

SpaceOrderRun& TheSpaceOrderRun() {
  static base::NoDestructor<SpaceOrderRun> run;
  return *run;
}

PrefService& DemoLocalState() {
  return *g_browser_process->local_state();
}

std::vector<std::string> SpaceIds() {
  std::vector<std::string> ids;
  for (const Space& space : ReadSpaces(DemoLocalState(), chrome::kInitialProfile)) {
    ids.push_back(space.id);
  }
  return ids;
}

SidebarFooterView* DemoFooter(BrowserWindowInterface* browser) {
  const std::vector<SidebarFooterView*> footers =
      FindViewsForDemo<SidebarFooterView>(WindowViewForDemo(browser));
  return footers.size() == 1 ? footers[0] : nullptr;
}

// The footer's space buttons, in the row's order.
std::vector<views::View*> SpaceButtons(SidebarFooterView* footer) {
  std::vector<views::View*> buttons;
  for (SpaceButton* button : FindViewsForDemo<SpaceButton>(footer)) {
    buttons.push_back(button);
  }
  std::ranges::sort(buttons, {}, [](const views::View* button) { return button->x(); });
  return buttons;
}

std::string ShownSpace(BrowserWindowInterface* browser) {
  SidebarController* controller = SidebarController::FromBrowser(browser);
  if (!controller) {
    return std::string();
  }
  const std::vector<Space> spaces = controller->GetSpaces();
  const size_t active = controller->GetActiveIndex();
  return active < spaces.size() ? spaces[active].id : std::string();
}

void SpaceOrderCleanUp() {
  SpaceOrderRun& run = TheSpaceOrderRun();
  RemoveSpace(DemoLocalState(), kDemoSpaceB);
  RemoveSpace(DemoLocalState(), kDemoSpaceC);
  if (!run.first.empty()) {
    MoveSpace(DemoLocalState(), run.first, 0);
  }
}

// The dialog over the window asking about deleting `name`, if one is showing.
views::Widget* DeleteQuestion(BrowserWindowInterface* browser, const std::u16string& name) {
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(browser);
  if (!view || !view->GetWidget()) {
    return nullptr;
  }
  for (views::Widget* child :
       views::Widget::GetAllOwnedWidgets(view->GetWidget()->GetNativeView())) {
    if (child->IsVisible() && child->widget_delegate() &&
        child->widget_delegate()->GetWindowTitle() == DeleteSpaceTitle(name)) {
      return child;
    }
  }
  return nullptr;
}

void SpaceOrderFinish(std::string detail, bool pass) {
  SpaceOrderRun& run = TheSpaceOrderRun();
  const bool back = run.browser && ShownSpace(run.browser.get()) == run.first;
  SpaceOrderCleanUp();
  ReportDemo(kSpaceOrderMode, pass && back, detail + " switched_back=" + (back ? "1" : "0"));
}

// Delete, chosen in the question, deletes the space: the window goes back to another.
void SpaceOrderDeleted(std::string detail, bool pass) {
  SpaceOrderRun& run = TheSpaceOrderRun();
  const bool gone = !run.created.empty() && !std::ranges::contains(SpaceIds(), run.created);
  detail += std::string(" delete_after_yes=") + (gone ? "1" : "0");
  SidebarController* controller =
      run.browser ? SidebarController::FromBrowser(run.browser.get()) : nullptr;
  const std::vector<std::string> ids = SpaceIds();
  for (size_t i = 0; controller && i < ids.size(); ++i) {
    if (ids[i] == run.first) {
      controller->SwitchTo(i);
    }
  }
  PostDemoTask(base::BindOnce(&SpaceOrderFinish, detail, pass && gone), base::Milliseconds(500));
}

// Deleting asks first: a question over the window, and the space stays until Delete is chosen.
void SpaceOrderAskedToDelete(std::string detail, bool pass) {
  SpaceOrderRun& run = TheSpaceOrderRun();
  views::Widget* question =
      run.browser ? DeleteQuestion(run.browser.get(), u"Welcome demo") : nullptr;
  const bool asked =
      question && !run.created.empty() && std::ranges::contains(SpaceIds(), run.created);
  detail += std::string(" delete_asks=") + (asked ? "1" : "0");
  if (question && question->widget_delegate()->AsDialogDelegate()) {
    question->widget_delegate()->AsDialogDelegate()->AcceptDialog();
  }
  PostDemoTask(base::BindOnce(&SpaceOrderDeleted, detail, pass && asked), base::Milliseconds(500));
}

// A new space opens on the welcome page.
void SpaceOrderNewSpaceShown(std::string detail, bool pass) {
  SpaceOrderRun& run = TheSpaceOrderRun();
  SidebarController* controller =
      run.browser ? SidebarController::FromBrowser(run.browser.get()) : nullptr;
  if (!controller) {
    return SpaceOrderFinish(detail + " no window", false);
  }
  const std::vector<Space> spaces = controller->GetSpaces();
  const size_t active = controller->GetActiveIndex();
  const bool is_new = active < spaces.size() && spaces[active].name == "Welcome demo";
  content::WebContents* shown = run.browser->GetTabStripModel()->GetActiveWebContents();
  const bool welcome = is_new && shown && shown->GetVisibleURL() == GURL(kWelcomePageUrl);
  detail += std::string(" new_space_welcome=") + (welcome ? "1" : "0");
  if (is_new) {
    run.created = spaces[active].id;
    ConfirmDeleteSpace(controller, active);
  }
  PostDemoTask(base::BindOnce(&SpaceOrderAskedToDelete, detail, pass && welcome),
               base::Milliseconds(500));
}

void SpaceOrderSwitchedBack(std::string detail, bool pass) {
  SpaceOrderRun& run = TheSpaceOrderRun();
  const bool back = run.browser && ShownSpace(run.browser.get()) == run.first;
  detail += std::string(" switched_back=") + (back ? "1" : "0");
  SidebarController* controller =
      run.browser ? SidebarController::FromBrowser(run.browser.get()) : nullptr;
  if (!controller) {
    return SpaceOrderFinish(detail, false);
  }
  controller->CreateSpace("Welcome demo", SpaceIcons()[3], FirstSpaceHue(), chrome::kInitialProfile,
                          std::u16string());
  PostDemoTask(base::BindOnce(&SpaceOrderNewSpaceShown, detail, pass && back),
               base::Milliseconds(800));
}

void SpaceOrderClicked(std::string detail, bool pass) {
  SpaceOrderRun& run = TheSpaceOrderRun();
  if (!run.browser) {
    return SpaceOrderCleanUp();
  }
  const bool switched = ShownSpace(run.browser.get()) == kDemoSpaceC;
  detail += std::string(" click_switches=") + (switched ? "1" : "0");
  SidebarController* controller = SidebarController::FromBrowser(run.browser.get());
  const std::vector<std::string> ids = SpaceIds();
  for (size_t i = 0; controller && i < ids.size(); ++i) {
    if (ids[i] == run.first) {
      controller->SwitchTo(i);
    }
  }
  PostDemoTask(base::BindOnce(&SpaceOrderSwitchedBack, detail, pass && switched),
               base::Milliseconds(500));
}

void SpaceOrderDropped() {
  SpaceOrderRun& run = TheSpaceOrderRun();
  SidebarFooterView* footer = run.browser ? DemoFooter(run.browser.get()) : nullptr;
  if (!footer) {
    SpaceOrderCleanUp();
    ReportDemo(kSpaceOrderMode, false, "the window or its footer went away");
    return;
  }
  const std::vector<std::string> ids = SpaceIds();
  const bool moved = ids == run.expected;
  const std::vector<views::View*> buttons = SpaceButtons(footer);
  // The row is rebuilt in the new order: its buttons' ids count up again.
  bool row = buttons.size() == ids.size();
  for (size_t i = 0; row && i < buttons.size(); ++i) {
    row = buttons[i]->GetID() == static_cast<int>(i) + 1;
  }
  const bool no_click = ShownSpace(run.browser.get()) == run.first;
  std::string detail = std::string("moved=") + (moved ? "1" : "0") + " row=" + (row ? "1" : "0") +
                       " drag_is_no_click=" + (no_click ? "1" : "0");
  if (buttons.size() < 3) {
    SpaceOrderCleanUp();
    ReportDemo(kSpaceOrderMode, false, detail + " no buttons");
    return;
  }
  // A click on space C's button, now next to last, switches to it.
  const gfx::Point c = buttons[buttons.size() - 2]->GetBoundsInScreen().CenterPoint();
  SendMouseForDemo(footer->GetWidget(), DemoMouse::kDown, c);
  SendMouseForDemo(footer->GetWidget(), DemoMouse::kUp, c);
  PostDemoTask(base::BindOnce(&SpaceOrderClicked, detail, moved && row && no_click),
               base::Milliseconds(500));
}

// Moves the pointer right a few points per event, as a hand would, then lets go.
void SpaceOrderDrag() {
  SpaceOrderRun& run = TheSpaceOrderRun();
  SidebarFooterView* footer = run.browser ? DemoFooter(run.browser.get()) : nullptr;
  if (!footer) {
    SpaceOrderCleanUp();
    ReportDemo(kSpaceOrderMode, false, "the window or its footer went away");
    return;
  }
  if (run.pointer.x() >= run.to_x) {
    const bool dragging = footer->IsDraggingSpaceForTesting();
    SendMouseForDemo(footer->GetWidget(), DemoMouse::kUp, run.pointer);
    if (!dragging) {
      SpaceOrderCleanUp();
      ReportDemo(kSpaceOrderMode, false, "the press never became a drag");
      return;
    }
    PostDemoTask(base::BindOnce(&SpaceOrderDropped), base::Milliseconds(500));
    return;
  }
  run.pointer.Offset(std::min(3, run.to_x - run.pointer.x()), 0);
  SendMouseForDemo(footer->GetWidget(), DemoMouse::kDragged, run.pointer);
  PostDemoTask(base::BindOnce(&SpaceOrderDrag), base::Milliseconds(16));
}

void SpaceOrderStart() {
  SpaceOrderRun& run = TheSpaceOrderRun();
  SidebarFooterView* footer = run.browser ? DemoFooter(run.browser.get()) : nullptr;
  const std::vector<views::View*> buttons =
      footer ? SpaceButtons(footer) : std::vector<views::View*>();
  if (buttons.size() != run.expected.size()) {
    SpaceOrderCleanUp();
    ReportDemo(kSpaceOrderMode, false,
               "a button per space expected, found " + base::NumberToString(buttons.size()));
    return;
  }
  run.pointer = buttons[0]->GetBoundsInScreen().CenterPoint();
  // Past the last button's middle (left to right: a right-to-left UI isn't checked).
  run.to_x = buttons.back()->GetBoundsInScreen().CenterPoint().x() + 6;
  SendMouseForDemo(footer->GetWidget(), DemoMouse::kDown, run.pointer);
  PostDemoTask(base::BindOnce(&SpaceOrderDrag), base::Milliseconds(100));
}

}  // namespace

void SpaceOrderAddSpaces(int tries) {
  SpaceOrderRun& run = TheSpaceOrderRun();
  if (!run.browser) {
    return;
  }
  run.first = ShownSpace(run.browser.get());
  // A fresh profile's first space is made once its window is up.
  if (run.first.empty() && tries < 50) {
    PostDemoTask(base::BindOnce(&SpaceOrderAddSpaces, tries + 1), base::Milliseconds(100));
    return;
  }
  if (run.first.empty()) {
    ReportDemo(kSpaceOrderMode, false, "the window shows no space");
    return;
  }
  MoveSpace(DemoLocalState(), run.first, 0);
  for (const auto& [id, name] : {std::pair(kDemoSpaceB, "B"), std::pair(kDemoSpaceC, "C")}) {
    Space space;
    space.id = id;
    space.name = name;
    space.icon = SpaceIcons()[1];
    space.hue = FirstSpaceHue();
    space.profile = chrome::kInitialProfile;
    AppendSpace(DemoLocalState(), space);
  }
  // Dragged from the front past the last button, the shown space goes last.
  run.expected = SpaceIds();
  run.expected.erase(run.expected.begin());
  run.expected.push_back(run.first);
  PostDemoTask(base::BindOnce(&SpaceOrderStart), base::Milliseconds(300));
}

std::vector<std::u16string> SpaceButtonNamesForDemo(BrowserWindowInterface* browser) {
  std::vector<std::u16string> names;
  if (SidebarFooterView* footer = DemoFooter(browser)) {
    for (views::View* button : SpaceButtons(footer)) {
      names.push_back(static_cast<views::LabelButton*>(button)->GetTooltipText());
    }
  }
  return names;
}

void RunSpaceOrderDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kSpaceOrderMode, base::Seconds(30));
  TheSpaceOrderRun().browser = browser->GetWeakPtr();
  SpaceOrderAddSpaces(0);
}

}  // namespace lb
