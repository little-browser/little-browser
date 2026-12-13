// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sidebar/section_heading_view.h"

#include <memory>

#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/views/tabs/common/tab_strip_view.h"
#include "lb/browser/tabs/sidebar_width.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "ui/base/metadata/metadata_impl_macros.h"
#include "ui/color/color_id.h"
#include "ui/gfx/font_list.h"
#include "ui/gfx/geometry/insets.h"
#include "ui/gfx/text_constants.h"
#include "ui/views/border.h"
#include "ui/views/controls/label.h"
#include "ui/views/layout/fill_layout.h"
#include "ui/views/view_utils.h"

namespace lb {

namespace {

constexpr int kHeight = 26;
// Collapsed strip: only a gap under the divider, for the drag's pin line.
constexpr int kCompactHeight = 8;
// The words line up with the tabs' favicons below them.
constexpr int kTextInset = 16;

// UI strings.
constexpr char16_t kPinned[] = u"Pinned";
constexpr char16_t kTabs[] = u"Tabs";

}  // namespace

SectionHeadingView::SectionHeadingView(BrowserWindowInterface* browser, Section section)
    : browser_(browser), section_(section) {
  SetLayoutManager(std::make_unique<views::FillLayout>());
  label_ = AddChildView(std::make_unique<views::Label>(section == Section::kPinned ? kPinned
                                                                                     : kTabs));
  label_->SetHorizontalAlignment(gfx::ALIGN_LEFT);
  // The sidebar draws on a layer that isn't opaque (the space's tint shows through), where Views
  // allows no subpixel text.
  label_->SetSubpixelRenderingEnabled(false);
  label_->SetEnabledColor(ui::kColorSysOnSurfaceSubtle);
  label_->SetFontList(
      gfx::FontList().DeriveWithSizeDelta(-2).DeriveWithWeight(gfx::Font::Weight::SEMIBOLD));
  label_->SetBorder(views::CreateEmptyBorder(gfx::Insets::TLBR(4, kTextInset, 0, kTextInset)));
}

SectionHeadingView::~SectionHeadingView() = default;

std::u16string SectionHeadingView::GetTextForTesting() const {
  return label_->GetVisible() ? std::u16string(label_->GetText()) : std::u16string();
}

// static
int SectionHeadingView::HeightFor(Section section, bool compact) {
  return SectionHeadingHeight(section == Section::kPinned, compact, kHeight, kCompactHeight);
}

gfx::Size SectionHeadingView::CalculatePreferredSize(
    const views::SizeBounds& available_size) const {
  const int width = available_size.width().is_bounded() ? available_size.width().value()
                                                         : this->width();
  return gfx::Size(width, HeightFor(section_, IsSidebarCompact(browser_, width)));
}

void SectionHeadingView::OnBoundsChanged(const gfx::Rect& previous_bounds) {
  if (width() > 0) {
    label_->SetVisible(!IsSidebarCompact(browser_, width()));
  }
}

BEGIN_METADATA(SectionHeadingView)
END_METADATA

SectionHeadingView* AsTabsHeading(views::View* view) {
  auto* heading = views::AsViewClass<SectionHeadingView>(view);
  return heading && heading->section() == SectionHeadingView::Section::kTabs ? heading : nullptr;
}

SectionHeadingView* FindTabsHeading(views::View* root) {
  if (!root) {
    return nullptr;
  }
  if (SectionHeadingView* heading = AsTabsHeading(root)) {
    return heading;
  }
  for (views::View* child : root->children()) {
    if (SectionHeadingView* heading = FindTabsHeading(child)) {
      return heading;
    }
  }
  return nullptr;
}

void AddSectionHeadings(TabStripView& tab_strip, BrowserWindowInterface* browser) {
  tab_strip.SetLbSectionHeadings(
      std::make_unique<SectionHeadingView>(browser, SectionHeadingView::Section::kPinned),
      std::make_unique<SectionHeadingView>(browser, SectionHeadingView::Section::kTabs));
}

}  // namespace lb
