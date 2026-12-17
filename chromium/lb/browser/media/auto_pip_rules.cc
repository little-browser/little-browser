// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/media/auto_pip_rules.h"

#include <tuple>

namespace lb {

std::optional<size_t> ChooseAutoPipPlayer(base::span<const AutoPipPlayer> players) {
  std::optional<size_t> chosen;
  for (size_t i = 0; i < players.size(); ++i) {
    const AutoPipPlayer& player = players[i];
    if (!player.in_top_frame || player.paused || player.muted || !player.pip_available) {
      continue;
    }
    if (!chosen || std::tie(player.visible, player.video_area) >
                       std::tie(players[*chosen].visible, players[*chosen].video_area)) {
      chosen = i;
    }
  }
  return chosen;
}

ContentSetting EffectiveAutoPipSetting(ContentSetting setting, bool off_the_record) {
  return off_the_record || setting == CONTENT_SETTING_BLOCK ? CONTENT_SETTING_BLOCK
                                                            : CONTENT_SETTING_ALLOW;
}

bool ActivatedOutsideAStrip(bool known_tab, bool in_a_window, bool was_activated) {
  return known_tab && !in_a_window ? false : was_activated;
}

bool StaysAwakeForAutoPip(const ParkingTab& tab) {
  return tab.in_picture_in_picture ||
         (tab.shown && tab.audible && tab.playing_video &&
          EffectiveAutoPipSetting(tab.setting, tab.off_the_record) == CONTENT_SETTING_ALLOW);
}

bool PopsOutWhenAppLeaves(const AppLeaving& tab) {
  return tab.shown && tab.eligible && tab.video_with_sound;
}

bool ChecksUrlAhead(const UrlCheckAhead& tab) {
  return tab.shown && tab.playing && !tab.in_picture_in_picture && tab.can_pop_out &&
         !tab.answered && !tab.checking;
}

bool OnlyKeepsUrlAnswer(bool shown) {
  return shown;
}

bool ForgetsUrlAnswer(bool committed, bool same_document, bool primary_main_frame,
                      bool in_picture_in_picture) {
  return committed && same_document && primary_main_frame && !in_picture_in_picture;
}

}  // namespace lb
