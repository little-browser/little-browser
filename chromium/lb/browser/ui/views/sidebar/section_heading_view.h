// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SIDEBAR_SECTION_HEADING_VIEW_H_
#define LB_BROWSER_UI_VIEWS_SIDEBAR_SECTION_HEADING_VIEW_H_

#include <string>

#include "base/memory/raw_ptr.h"
#include "ui/base/metadata/metadata_header_macros.h"
#include "ui/views/view.h"

class BrowserWindowInterface;
class TabStripView;

namespace views {
class Label;
}  // namespace views

namespace lb {

// A section's heading in the sidebar (docs/ux.md §2): "Pinned" above the pinned tabs, "Tabs"
// above today's tabs, each shown even when its section is empty. The divider above "Tabs", always
// shown, is Chromium's own separator (section-headings.patch); a tab dragged above the middle of
// "Tabs" is pinned, below it unpinned. Collapsed strip: "Pinned" goes, and "Tabs" is a gap under
// the divider, without its words.
class SectionHeadingView : public views::View {
  METADATA_HEADER(SectionHeadingView, views::View)

 public:
  enum class Section { kPinned, kTabs };

  SectionHeadingView(BrowserWindowInterface* browser, Section section);
  SectionHeadingView(const SectionHeadingView&) = delete;
  SectionHeadingView& operator=(const SectionHeadingView&) = delete;
  ~SectionHeadingView() override;

  Section section() const { return section_; }
  std::u16string GetTextForTesting() const;

  // How tall it is, in the collapsed strip (`compact`) or not: none for "Pinned" in the collapsed
  // strip, which the tab strip's layout then leaves out.
  static int HeightFor(Section section, bool compact);

  // views::View:
  gfx::Size CalculatePreferredSize(const views::SizeBounds& available_size) const override;
  void OnBoundsChanged(const gfx::Rect& previous_bounds) override;

 private:
  raw_ptr<BrowserWindowInterface> browser_;
  const Section section_;
  raw_ptr<views::Label> label_ = nullptr;
};

// `view` if it is the "Tabs" heading, the line a drag crosses to pin or unpin; null if not.
SectionHeadingView* AsTabsHeading(views::View* view);

// The "Tabs" heading in `root` or under it; null if none.
SectionHeadingView* FindTabsHeading(views::View* root);

// Hook called by Chromium's VerticalTabStripRegionView when it gets its tab strip
// (desktop/patches/lb/sidebar-hooks.patch): puts both headings into `tab_strip`
// (desktop/patches/lb/section-headings.patch).
void AddSectionHeadings(TabStripView& tab_strip, BrowserWindowInterface* browser);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SIDEBAR_SECTION_HEADING_VIEW_H_
