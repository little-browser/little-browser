// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/importer/import_keyring_linux.h"

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/functional/function_ref.h"
#include "base/synchronization/waitable_event.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"
#include "dbus/bus.h"
#include "dbus/error.h"
#include "dbus/message.h"
#include "dbus/object_path.h"
#include "dbus/object_proxy.h"

namespace lb {

namespace {

constexpr char kService[] = "org.freedesktop.secrets";
constexpr char kServicePath[] = "/org/freedesktop/secrets";
constexpr char kServiceInterface[] = "org.freedesktop.Secret.Service";
constexpr char kPromptInterface[] = "org.freedesktop.Secret.Prompt";
constexpr char kPromptCompleted[] = "Completed";
constexpr char kSessionInterface[] = "org.freedesktop.Secret.Session";
constexpr char kSchema[] = "chrome_libsecret_os_crypt_password_v2";
constexpr char kKWalletInterface[] = "org.kde.KWallet";
// The name KWallet shows when it asks the user to let us into the wallet.
constexpr char kKWalletAppId[] = "Little Browser";
// How often a locked item is looked at again while the keyring's prompt is open, for keyrings
// whose answer doesn't come as a signal.
constexpr base::TimeDelta kUnlockPoll = base::Milliseconds(250);
constexpr base::TimeDelta kTimeout = base::Seconds(5);

// Runs `task` where `bus` takes its blocking calls: on its D-Bus thread, this thread waiting for
// it, when it has one (so that thread can deliver signals between the calls); else here.
void OnBus(dbus::Bus* bus, base::FunctionRef<void()> task) {
  if (!bus->HasDBusThread()) {
    task();
    return;
  }
  base::WaitableEvent done;
  bus->GetDBusTaskRunner()->PostTask(FROM_HERE,
                                     base::BindOnce(
                                         [](base::FunctionRef<void()> task,
                                            base::WaitableEvent* done) {
                                           task();
                                           done->Signal();
                                         },
                                         task, &done));
  done.Wait();
}

std::unique_ptr<dbus::Response> Call(dbus::Bus* bus,
                                     dbus::ObjectProxy* proxy,
                                     const char* interface,
                                     const char* method,
                                     base::FunctionRef<void(dbus::MessageWriter&)> args,
                                     base::TimeDelta timeout = kTimeout) {
  dbus::MethodCall call(interface, method);
  dbus::MessageWriter writer(&call);
  args(writer);
  std::unique_ptr<dbus::Response> response;
  OnBus(bus, [&] {
    auto result = proxy->CallMethodAndBlock(&call, timeout.InMilliseconds());
    if (result.has_value()) {
      response = std::move(result.value());
    }
  });
  return response;
}

struct Items {
  std::vector<dbus::ObjectPath> unlocked;
  std::vector<dbus::ObjectPath> locked;
};

std::optional<Items> SearchItems(dbus::Bus* bus,
                                 dbus::ObjectProxy* service,
                                 const std::string& application) {
  std::unique_ptr<dbus::Response> response =
      Call(bus, service, kServiceInterface, "SearchItems", [&](dbus::MessageWriter& w) {
        dbus::MessageWriter dict(nullptr);
        w.OpenArray("{ss}", &dict);
        for (const auto& [key, value] :
             {std::pair<const char*, std::string>{"application", application},
              std::pair<const char*, std::string>{"xdg:schema", kSchema}}) {
          dbus::MessageWriter entry(nullptr);
          dict.OpenDictEntry(&entry);
          entry.AppendString(key);
          entry.AppendString(value);
          dict.CloseContainer(&entry);
        }
        w.CloseContainer(&dict);
      });
  Items items;
  if (!response) {
    return std::nullopt;
  }
  dbus::MessageReader reader(response.get());
  if (!reader.PopArrayOfObjectPaths(&items.unlocked) ||
      !reader.PopArrayOfObjectPaths(&items.locked)) {
    return std::nullopt;
  }
  return items;
}

// The keyring's answer to its prompt: its Completed signal, which the bus's filter sees on the
// D-Bus thread.
struct PromptAnswer {
  std::string path;
  base::WaitableEvent completed;
  bool dismissed = false;  // written before `completed` is signalled
};

DBusHandlerResult SeePromptAnswer(DBusConnection*, DBusMessage* raw, void* data) {
  auto* answer = static_cast<PromptAnswer*>(data);
  if (dbus_message_get_type(raw) != DBUS_MESSAGE_TYPE_SIGNAL) {
    return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
  }
  dbus_message_ref(raw);  // the Signal takes this reference
  std::unique_ptr<dbus::Signal> signal = dbus::Signal::FromRawMessage(raw);
  if (signal->GetInterface() == kPromptInterface && signal->GetMember() == kPromptCompleted &&
      signal->GetPath().value() == answer->path && !answer->completed.IsSignaled()) {
    dbus::MessageReader reader(signal.get());
    bool dismissed = true;
    reader.PopBool(&dismissed);
    answer->dismissed = dismissed;
    answer->completed.Signal();
  }
  return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
}

// Unlocks `locked`, showing the keyring's prompt when it asks for one, and waits for the items to
// come back unlocked; the unlocked ones, empty when they stay locked or the user dismisses the
// prompt.
std::vector<dbus::ObjectPath> Unlock(dbus::Bus* bus,
                                     dbus::ObjectProxy* service,
                                     const std::string& application,
                                     const std::vector<dbus::ObjectPath>& locked,
                                     base::TimeDelta wait) {
  std::unique_ptr<dbus::Response> response =
      Call(bus, service, kServiceInterface, "Unlock",
           [&](dbus::MessageWriter& w) { w.AppendArrayOfObjectPaths(locked); });
  if (!response) {
    return {};
  }
  dbus::MessageReader reader(response.get());
  std::vector<dbus::ObjectPath> unlocked;
  dbus::ObjectPath prompt;
  if (!reader.PopArrayOfObjectPaths(&unlocked) || !reader.PopObjectPath(&prompt)) {
    return {};
  }
  if (!unlocked.empty() || prompt.value() == "/") {
    return unlocked;
  }
  // The keyring asks the user (its own dialog), and answers with a signal from the prompt,
  // listened for before the prompt is shown.
  PromptAnswer answer;
  answer.path = prompt.value();
  const std::string rule = std::string("type='signal',interface='") + kPromptInterface +
                           "',member='" + kPromptCompleted + "',path='" + prompt.value() + "'";
  OnBus(bus, [&] {
    if (bus->Connect()) {
      bus->AddFilterFunction(&SeePromptAnswer, &answer);
      dbus::Error error;
      bus->AddMatch(rule, &error);
    }
  });
  std::vector<dbus::ObjectPath> result;
  if (Call(bus, bus->GetObjectProxy(kService, prompt), kPromptInterface, "Prompt",
           [](dbus::MessageWriter& w) { w.AppendString(""); })) {
    // The items are looked at again too: not every keyring sends the signal.
    for (base::TimeTicks end = base::TimeTicks::Now() + wait; base::TimeTicks::Now() < end;) {
      const bool completed = answer.completed.TimedWait(kUnlockPoll);
      if (completed && answer.dismissed) {
        break;
      }
      std::optional<Items> items = SearchItems(bus, service, application);
      if (!items) {
        break;
      }
      if (!items->unlocked.empty() || completed) {
        result = items->unlocked;
        break;
      }
    }
  }
  OnBus(bus, [&] {
    if (bus->IsConnected()) {
      dbus::Error error;
      bus->RemoveMatch(rule, &error);
      bus->RemoveFilterFunction(&SeePromptAnswer, &answer);
    }
  });
  return result;
}

std::optional<bool> PopBool(dbus::Response* response) {
  bool value = false;
  if (!response || !dbus::MessageReader(response).PopBool(&value)) {
    return std::nullopt;
  }
  return value;
}

}  // namespace

std::string ReadKeyringPassword(dbus::Bus* bus,
                                const std::string& application,
                                base::TimeDelta unlock_wait) {
  dbus::ObjectProxy* service = bus->GetObjectProxy(kService, dbus::ObjectPath(kServicePath));
  // A plain session: the secret comes over the bus as it is, as Chromium's own reader has it.
  std::unique_ptr<dbus::Response> opened =
      Call(bus, service, kServiceInterface, "OpenSession", [](dbus::MessageWriter& w) {
        w.AppendString("plain");
        w.AppendVariantOfString("");
      });
  if (!opened) {
    return std::string();  // no keyring running
  }
  dbus::MessageReader opened_reader(opened.get());
  dbus::MessageReader ignored(nullptr);
  dbus::ObjectPath session;
  if (!opened_reader.PopVariant(&ignored) || !opened_reader.PopObjectPath(&session)) {
    return std::string();
  }
  std::string password;
  std::optional<Items> items = SearchItems(bus, service, application);
  std::vector<dbus::ObjectPath> unlocked;
  if (items) {
    unlocked = !items->unlocked.empty() || items->locked.empty()
                   ? items->unlocked
                   : Unlock(bus, service, application, items->locked, unlock_wait);
  }
  if (!unlocked.empty()) {
    // The first item: Chromium keeps one per application.
    std::unique_ptr<dbus::Response> secrets =
        Call(bus, service, kServiceInterface, "GetSecrets", [&](dbus::MessageWriter& w) {
          w.AppendArrayOfObjectPaths({unlocked.front()});
          w.AppendObjectPath(session);
        });
    if (secrets) {
      dbus::MessageReader reader(secrets.get());
      dbus::MessageReader dict(nullptr);
      dbus::MessageReader entry(nullptr);
      dbus::MessageReader secret(nullptr);
      dbus::ObjectPath item;
      dbus::ObjectPath secret_session;
      base::span<const uint8_t> parameters;
      base::span<const uint8_t> value;
      if (reader.PopArray(&dict) && dict.PopDictEntry(&entry) && entry.PopObjectPath(&item) &&
          entry.PopStruct(&secret) && secret.PopObjectPath(&secret_session) &&
          secret.PopArrayOfBytes(&parameters) && secret.PopArrayOfBytes(&value)) {
        password.assign(value.begin(), value.end());
      }
    }
  }
  Call(bus, bus->GetObjectProxy(kService, session), kSessionInterface, "Close",
       [](dbus::MessageWriter&) {});
  return password;
}

std::string ReadKWalletPassword(dbus::Bus* bus,
                                const std::string& service_name,
                                const std::string& path,
                                const std::string& folder,
                                const std::string& entry,
                                base::TimeDelta unlock_wait) {
  dbus::ObjectProxy* kwallet = bus->GetObjectProxy(service_name, dbus::ObjectPath(path));
  auto no_args = [](dbus::MessageWriter&) {};
  std::unique_ptr<dbus::Response> enabled =
      Call(bus, kwallet, kKWalletInterface, "isEnabled", no_args);
  if (!PopBool(enabled.get()).value_or(false)) {
    return std::string();  // no KWallet, or turned off
  }
  std::unique_ptr<dbus::Response> network =
      Call(bus, kwallet, kKWalletInterface, "networkWallet", no_args);
  std::string wallet;
  if (!network || !dbus::MessageReader(network.get()).PopString(&wallet)) {
    return std::string();
  }
  // Opening asks the user for the wallet's password when it is closed, and answers once they
  // have: a refusal at once, so the wait is only for a user who hasn't answered yet.
  std::unique_ptr<dbus::Response> opened = Call(
      bus, kwallet, kKWalletInterface, "open",
      [&](dbus::MessageWriter& w) {
        w.AppendString(wallet);
        w.AppendInt64(0);  // no window to put the dialog over
        w.AppendString(kKWalletAppId);
      },
      unlock_wait);
  int32_t handle = -1;
  if (!opened || !dbus::MessageReader(opened.get()).PopInt32(&handle) || handle < 0) {
    return std::string();
  }
  std::string password;
  std::unique_ptr<dbus::Response> has_entry =
      Call(bus, kwallet, kKWalletInterface, "hasEntry", [&](dbus::MessageWriter& w) {
        w.AppendInt32(handle);
        w.AppendString(folder);
        w.AppendString(entry);
        w.AppendString(kKWalletAppId);
      });
  if (PopBool(has_entry.get()).value_or(false)) {
    std::unique_ptr<dbus::Response> read =
        Call(bus, kwallet, kKWalletInterface, "readPassword", [&](dbus::MessageWriter& w) {
          w.AppendInt32(handle);
          w.AppendString(folder);
          w.AppendString(entry);
          w.AppendString(kKWalletAppId);
        });
    if (read) {
      dbus::MessageReader(read.get()).PopString(&password);
    }
  }
  Call(bus, kwallet, kKWalletInterface, "close", [&](dbus::MessageWriter& w) {
    w.AppendInt32(handle);
    w.AppendBool(false);  // others may have it open
    w.AppendString(kKWalletAppId);
  });
  return password;
}

}  // namespace lb
