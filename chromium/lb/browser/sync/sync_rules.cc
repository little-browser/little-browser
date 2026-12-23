// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_rules.h"

#include <algorithm>

#include "base/strings/string_util.h"
#include "net/base/net_errors.h"
#include "net/http/http_request_headers.h"
#include "net/http/http_util.h"
#include "services/network/public/cpp/header_util.h"

namespace lb {

RequestHeaderUse UseOfRequestHeader(std::string_view name, std::string_view value) {
  if (base::EqualsCaseInsensitiveASCII(name, net::HttpRequestHeaders::kContentLength) ||
      base::EqualsCaseInsensitiveASCII(name, net::HttpRequestHeaders::kHost)) {
    return RequestHeaderUse::kLeave;
  }
  if (!net::HttpUtil::IsValidHeaderName(name) || !net::HttpUtil::IsValidHeaderValue(value) ||
      !network::IsRequestHeaderSafe(name, value)) {
    return RequestHeaderUse::kRefuse;
  }
  return RequestHeaderUse::kSend;
}

uint16_t AnswerStatus(bool has_headers, int response_code, bool has_body, int net_error) {
  if (!has_headers || !has_body || net_error != net::OK || response_code <= 0 ||
      response_code > 999) {
    return 0;
  }
  return static_cast<uint16_t>(response_code);
}

std::vector<std::pair<std::string, std::string>> Utf8Headers(
    std::vector<std::pair<std::string, std::string>> headers) {
  std::erase_if(headers, [](const std::pair<std::string, std::string>& h) {
    return !base::IsStringUTF8(h.first) || !base::IsStringUTF8(h.second);
  });
  return headers;
}

void RequestProgress::Progressed(uint64_t sent, uint64_t received, base::TimeTicks now) {
  if (sent > sent_ || received > received_) {
    last_ = now;
  }
  sent_ = std::max(sent_, sent);
  received_ = std::max(received_, received);
}

bool RequestProgress::TimedOut(base::TimeTicks now) const {
  return now - last_ > kStalledAfter || now - start_ > kAtMost;
}

bool LoadableSyncState(std::string_view state) {
  return base::IsStringUTF8(state);
}

bool SyncStopped(SyncState state) {
  return state == SyncState::kRemoved || state == SyncState::kGroupGone;
}

LoadedStep LoadedStepFor(bool group_gone, bool turning_off) {
  if (group_gone) {
    return turning_off ? LoadedStep::kForget : LoadedStep::kStop;
  }
  return turning_off ? LoadedStep::kTurnOff : LoadedStep::kSync;
}

std::optional<SyncState> StateAfterStopping(SyncState stopped, bool turning_off) {
  if (turning_off) {
    return std::nullopt;
  }
  return stopped;
}

ProfilesStart ProfilesStartFor(bool sends_own_copy) {
  return sends_own_copy ? ProfilesStart::kSendThenApply : ProfilesStart::kApplyThenSend;
}

TurnOnStep TurnOnFrom(SyncState state) {
  switch (state) {
    case SyncState::kOff:
      return TurnOnStep::kStart;
    case SyncState::kRemoved:
    case SyncState::kGroupGone:
      return TurnOnStep::kForgetFirst;
    case SyncState::kLoading:
    case SyncState::kOn:
      break;
  }
  return TurnOnStep::kRefuse;
}

std::optional<int> SyncChecks::Start() {
  if (checking_) {
    again_ = true;
    return std::nullopt;
  }
  checking_ = true;
  return ++check_;
}

bool SyncChecks::AgainIfRunning() {
  if (checking_) {
    again_ = true;
  }
  return checking_;
}

void SyncChecks::TurnOff() {
  turning_off_ = true;
  leave_retried_ = false;
}

bool SyncChecks::Current(int check) const {
  return checking_ && check == check_;
}

SyncCheckNote CheckNoteOf(bool unreachable, bool full) {
  if (unreachable) {
    return SyncCheckNote::kUnreachable;
  }
  return full ? SyncCheckNote::kFull : SyncCheckNote::kNone;
}

SyncChecks::Next SyncChecks::Ended(int check, SyncCheckNote how) {
  if (!Current(check)) {
    return Next::kDropped;
  }
  checking_ = false;
  last_ = how;
  const bool again = again_;
  again_ = false;
  if (turning_off_) {
    // A check asked for after this one started may not have taken the leaving up; one that
    // didn't reach the store, or found no room there, didn't either (one more try, then the
    // device leaves anyway).
    if (again) {
      return Next::kCheckAgain;
    }
    if (how != SyncCheckNote::kNone && !leave_retried_) {
      leave_retried_ = true;
      return Next::kCheckAgain;
    }
    turning_off_ = false;
    leave_retried_ = false;
    return Next::kLeave;
  }
  return again ? Next::kCheckAgain : Next::kWait;
}

bool SyncChecks::Reset() {
  const bool turning_off = turning_off_;
  ++check_;
  checking_ = false;
  again_ = false;
  turning_off_ = false;
  last_ = SyncCheckNote::kNone;
  leave_retried_ = false;
  return turning_off;
}

int SyncFlow::Start() {
  running_ = true;
  return ++flow_;
}

void SyncFlow::End() {
  running_ = false;
}

bool JoinReplace::TakeForJoin() {
  const bool replace = replace_;
  replace_ = false;
  return replace;
}

bool JoinReplace::TakeForRestore() {
  replace_ = false;
  return false;
}

PendingPhrase::PendingPhrase() = default;
PendingPhrase::~PendingPhrase() = default;

void PendingPhrase::Ended(const std::vector<std::string>& words) {
  if (words_ == words) {
    Clear();
  }
}

bool KeepsMirrorTarget(SyncState state, int asked_group, int group) {
  return state == SyncState::kOn && asked_group == group;
}

}  // namespace lb
