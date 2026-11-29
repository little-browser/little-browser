// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sidebar/sidebar_edge_watcher.h"

#include <memory>
#include <set>
#include <utility>

#include "base/containers/span.h"
#include "base/functional/callback.h"
#include "base/location.h"
#include "base/memory/raw_ptr.h"
#include "base/message_loop/message_pump_for_ui.h"
#include "base/task/current_thread.h"
#include "ui/events/devices/x11/xinput_util.h"
#include "ui/gfx/x/connection.h"
#include "ui/gfx/x/event.h"
#include "ui/gfx/x/xinput.h"
#include "ui/ozone/public/ozone_platform.h"

namespace lb {

namespace {

// X11: raw pointer moves from the X server, which it sends wherever the pointer is, through an X
// connection of its own (as Chromium's XUserInputMonitor has one): what a connection asks the
// root window for replaces what it asked before, so Chromium's own requests stay as they are.
// Raw events only observe: clicks still go to whatever is under the pointer. One connection for
// all the windows' watchers, open while one of them is.
class RawMotionSource : public x11::EventObserver, public base::MessagePumpForUI::FdWatcher {
 public:
  // The one there is, opened if there is none; null where X11 has no XInput2.
  static RawMotionSource* Get() {
    if (!g_source) {
      x11::Connection* main = x11::Connection::Get();
      std::unique_ptr<x11::Connection> connection = main ? main->Clone() : nullptr;
      if (connection && connection->Ready() && connection->xinput().present()) {
        g_source = new RawMotionSource(std::move(connection));
      }
    }
    return g_source;
  }

  RawMotionSource(const RawMotionSource&) = delete;
  RawMotionSource& operator=(const RawMotionSource&) = delete;

  void Add(const base::RepeatingClosure* on_move) { watchers_.insert(on_move); }
  // Closes the connection once no window watches.
  void Remove(const base::RepeatingClosure* on_move) {
    watchers_.erase(on_move);
    if (watchers_.empty()) {
      g_source = nullptr;
      delete this;
    }
  }

  // base::MessagePumpForUI::FdWatcher: a burst of moves arrives at once, and each strip looks
  // once.
  void OnFileCanReadWithoutBlocking(int fd) override {
    moved_ = false;
    connection_->DispatchAll();
    if (moved_) {
      // A copy: a strip may close its window, and so its watcher, as it looks.
      const std::set<const base::RepeatingClosure*> watchers = watchers_;
      for (const base::RepeatingClosure* on_move : watchers) {
        if (g_source == this && watchers_.contains(on_move)) {
          on_move->Run();
        }
      }
    }
  }
  void OnFileCanWriteWithoutBlocking(int fd) override {}

  // x11::EventObserver:
  void OnEvent(const x11::Event& event) override {
    auto* raw = event.As<x11::Input::RawDeviceEvent>();
    if (raw && raw->opcode == x11::Input::RawDeviceEvent::RawMotion) {
      moved_ = true;
    }
  }

 private:
  explicit RawMotionSource(std::unique_ptr<x11::Connection> connection)
      : connection_(std::move(connection)) {
    connection_->AddEventObserver(this);
    x11::Input::XIEventMask mask{};
    ui::SetXinputMask(base::byte_span_from_ref(mask), x11::Input::RawDeviceEvent::RawMotion);
    connection_->xinput().XISelectEvents(
        {connection_->default_root(), {{x11::Input::DeviceId::AllMaster, {mask}}}});
    connection_->Flush();
    // On the UI thread's own message pump, as Chromium's X11 event source watches its connection.
    base::CurrentUIThread::Get()->WatchFileDescriptor(
        connection_->GetFd(), /*persistent=*/true, base::MessagePumpForUI::WATCH_READ, &watch_,
        this);
  }

  ~RawMotionSource() override {
    watch_.StopWatchingFileDescriptor();
    connection_->RemoveEventObserver(this);
  }

  static inline RawMotionSource* g_source = nullptr;

  std::unique_ptr<x11::Connection> connection_;
  std::set<const base::RepeatingClosure*> watchers_;
  base::MessagePumpForUI::FdWatchController watch_{FROM_HERE};
  bool moved_ = false;
};

// One window's watcher, on the shared connection.
class SidebarEdgeWatcherX11 : public SidebarEdgeWatcher {
 public:
  SidebarEdgeWatcherX11(RawMotionSource* source, base::RepeatingClosure on_move)
      : source_(source), on_move_(std::move(on_move)) {
    source_->Add(&on_move_);
  }
  ~SidebarEdgeWatcherX11() override { source_->Remove(&on_move_); }

 private:
  raw_ptr<RawMotionSource> source_;
  base::RepeatingClosure on_move_;
};

// Wayland tells an app nothing about the pointer outside its own surfaces: there only the
// window's own margin slides the sidebar in (docs/ux.md §2).
class SidebarEdgeWatcherNone : public SidebarEdgeWatcher {};

}  // namespace

// static
std::unique_ptr<SidebarEdgeWatcher> SidebarEdgeWatcher::Create(base::RepeatingClosure on_move) {
  if (ui::OzonePlatform::GetPlatformNameForTest() == "x11" && base::CurrentUIThread::IsSet()) {
    if (RawMotionSource* source = RawMotionSource::Get()) {
      return std::make_unique<SidebarEdgeWatcherX11>(source, std::move(on_move));
    }
  }
  return std::make_unique<SidebarEdgeWatcherNone>();
}

}  // namespace lb
