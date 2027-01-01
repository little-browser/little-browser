# Little Browser — Screen layout & interaction

> Companion to [design.md](design.md). Base: **Arc's approach** (sidebar-first, content-first,
> keyboard-first), trimmed to our minimal feature set. How the desktop sidebar is built:
> [desktop-ui.md](desktop-ui.md).

This describes what the browser does on macOS and, for phones and tablets, on Android
(section 10). What is specified but not built yet, on any platform, is listed in the last
section, [Not built yet](#not-built-yet).

---

## 1. Principles

1. **Content first.** The page fills almost the whole window. No bookmarks bar, no status bar.
   Browser chrome lives in one sidebar (or Chromium's tab row and toolbar with tabs on top); on
   desktop the toolbar (back, forward, reload, address, extensions, menu) is at the sidebar's top,
   and nothing is above the page ([desktop-ui.md](desktop-ui.md)).
2. **One place for everything.** Tabs, spaces and the address are all in the sidebar.
3. **Keyboard first.** A command bar opens everything: new tab, search, switch tab, commands.
   Every action has a shortcut; nothing needs a mouse.
4. **Calm.** No badges, promos, pop-ups, "what's new" pages or permission nags. Nothing moves unless
   the user caused it.
5. **Fluent.** Every transition is animated, short (≤ 240 ms), interruptible, and spatially
   consistent: spaces sit left→right, so swiping and animations always move the same way.
6. **Forgiving, not undoable.** Pinned tabs never disappear: closing one puts it to sleep. Other
   closing is deliberate and final: there is no Reopen Closed Tab, group or window.

---

## 2. Desktop window — sidebar mode (default)

```
┌───────────────────┬──────────────────────────────────────────────────┐
│ ●●● ≡ ‹ › ⟳ ⌕ ⤓ ⋮ │╭────────────────────────────────────────────────╮│
│ ╭ github.com 🧩╮ ││                                                ││
│ ▸ Personal        ││                                                ││
│   Pinned          ││                                                ││
│   📌 Calendar     ││             page (rounded, inset)              ││
│   📌 Mail         ││                                                ││
│ ───────────────── ││                                                ││
│   Tabs            ││                                                ││
│   ◦ Hacker News   ││                                                ││
│   ◦ MDN: flexbox  ││                                                ││
│                   ││                                                ││
│                   ││                                                ││
│    🏠 💼 🎨    ＋ │╰────────────────────────────────────────────────╯│
└───────────────────┴──────────────────────────────────────────────────┘
```

The toolbar is at the top of the sidebar: its buttons are the title row, as in Arc (the window
controls, the sidebar toggle, back, forward, reload, then Tab Search, downloads and the menu), and
the address is on a row of its own under it ([desktop-ui.md](desktop-ui.md)), as in Arc: the
page's domain alone (`gitlab.com`, without "www." or the path), then the zoom and bookmark icons
and every extension's icon at its end. Chromium pins a new extension's icon, and those installed
before are pinned once; one the user unpins stays off. There is no Install icon: the ⋮ menu still
installs a site as an app. Its menu's "Always show full URLs" shows the whole address instead.
Nothing is above the page: it is inset 8 px on every side, and a press in the margin above it drags the window, as the title row does. A click on the address, or ⌘L, opens
the command bar with the full address selected (section 4); the icon left of it opens the site's
info.
Find (Cmd+F) opens at the page's top right. In fullscreen the toolbar stays in the sidebar and the
window controls are macOS's, in the title bar it shows at the top of the screen, so the title row
starts with the sidebar toggle. Little windows (section 8) and tabs on top (section 3) keep
Chromium's toolbar row above the page.
On Linux the window controls (minimise, maximise, close) are Chromium's own, in the title row as
on macOS: at its start or its end, as the desktop's button layout has them (at the end on GNOME and
KDE Plasma by default), so the title row ends with them there. With Chromium's "Use system title
bar" on, the desktop's own title bar is above the window instead.

Sidebar zones, top to bottom:

| Zone | Content | Notes |
|---|---|---|
| Title row | One row, as in Arc: the window controls, the sidebar toggle, back, forward, reload, then at its end Tab Search, downloads and the menu | Drag area for the window where it has no button. Tab Search is always there: no Pin/Unpin in its menu or the window's, and no switch for it in Settings. Buttons that don't fit go into Chromium's » overflow menu |
| Address | The page's domain, on its own row under the title row, with the extensions' icons at its end | |
| Space header | Icon + name of the current space; a profile badge (🔒 and the profile's name) if it isn't the default profile | Space colour tints the sidebar |
| Pinned tabs | Under the **Pinned** heading. Per space, persistent; **list rows** (icon and title), not tiles, and pinned tab groups among them (section 6.1). Drag to reorder; drag across the **Tabs** heading (or use the right-click menu) to pin and unpin; the middle of the heading is the line | Each keeps a link, the page it goes back to when closed; asleep, its row shows its link's title (section 6) |
| Divider + Tabs | A divider, then the **Tabs** heading | Both headings and the divider show even when a section is empty, so a tab can always be dragged into either. New tab is ⌘T, the footer's ＋ and the menus |
| Today tabs | Under the **Tabs** heading: unpinned tabs, in the tab strip's order | |
| Footer | Space switcher (each space's icon, the current one highlighted; right-click for its menu, section 5), **＋** in the bottom-right corner | ＋ opens a menu: New space, then, set apart, the tab actions: New tab, New split view (only while a page is open), New tab group |

- **Tabs are a list only** in the sidebar, on desktop and on wide tablets: no cards with page
  previews. The sidebar's width would show few at a time, and the page is on screen beside the
  list. Cards are for mobile: a phone's home page, which covers the page (section 10).
- **The tabs scroll as a whole**: the headings, pinned tabs, the divider and today's tabs move up and down
  together between the space header and the footer, which stay put, however many pinned tabs
  there are. Dragging a tab near the top or bottom of that area scrolls it, and showing a tab
  brings its row into sight.
- **Page area** is inset by 8 px on every side with rounded corners and a soft shadow; this frames the page and
  makes the sidebar feel like part of the window, not a toolbar.
- **Hide the sidebar** with its toggle in the title row, or Shift+Cmd+L (the View menu's Collapse
  Vertical Tabs). The page then fills the window
  but for an 8 px margin on the left, the same as on its right and below it, and nothing of the
  sidebar stays on screen, not even the window controls: they show again when the sidebar slides in
  or is shown. Resting the pointer on the window's left edge (that margin), or up to 60 pt to the
  left of the window within its height, slides the sidebar in *over* the page, the window's full
  height, at the sidebar's width, with its toolbar, and it slides out when the pointer
  leaves (the sidebar and that zone), unless a popup from its toolbar (the menu, the site's info,
  an extension's popup) is open: it stays until that closes. It slides in above an open Peek too
  (§7). The zone outside works only for the active window while
  Little Browser is the app in front, and doesn't block clicks there. On Linux it works under X11;
  Wayland tells an app nothing about the pointer outside its windows, so there only the margin
  slides the sidebar in. Dragging its edge while it is slid in resizes it there; it stays hidden, and the new
  width is the sidebar's when it is shown again. Showing it while it is slid in keeps it at its
  width while the page makes room. A hidden sidebar always slides in, never staying a column
  of icons beside the page: Chromium's "Expand on hover" is always on, with no toggle for it in
  the menus or Settings.
- **Sidebar width** is draggable, shown or slid in, from 312 px, just room for the title row's
  buttons, to 600 px. It opens at 312 px.
- **Load progress**: while the shown page loads, a thin line (2 px) in the window's colour runs
  just above the page (in fullscreen, where the page has no margin above it, along its top edge;
  in a little window and with tabs on top, under the toolbar row), as far as
  the page has loaded. It shows in
  every window, with the sidebar shown or hidden and in little windows. It never runs back during a
  load; when the load is done it fills and fades out. Changes within a page ("#" links) don't
  show it, and switching to a tab that is still loading shows that tab's progress straight away.
  With reduced motion it jumps to each step and disappears without a fade.
- Light/dark follows the OS; space colour is a subtle tint, never a saturated block.
- **Ads** are blocked on every site by the built-in blocker. When a site doesn't work, or to
  support it, the site-info panel (the icon left of the address) → "Cookies and site data" has an
  **Ads** switch next to the third-party cookies one; the command bar has "Allow ads on this site".
  That panel is the one place for both switches: there is no third-party cookies "eye" icon in the
  address bar.

## 3. Desktop window — top mode

For people who prefer horizontal tabs. Two rows: tabs, then a toolbar with navigation and the
full address — upstream Chromium's own layout:

```
┌──────────────────────────────────────────────────────────────────────┐
│ ● ● ●  (📌)(📌) │ GitHub ✕ │ Hacker News │ +                         │
│ ‹ › ⟳  🔒 github.com                                                 │
├──────────────────────────────────────────────────────────────────────┤
│                               page                                   │
└──────────────────────────────────────────────────────────────────────┘
```

- Pinned tabs shrink to icons; today tabs are chips with titles.
- The command bar, Peek and the little window work the same as in sidebar mode. The tab row has
  no space controls: spaces are switched from the command bar ("Next space", "Previous space").
- In the real browser this is Chromium's upstream horizontal tab strip and toolbar; no layout
  patches. The command bar's "Tabs on top" turns it on; the View menu's Show Tabs Vertically
  brings the sidebar back.

## 4. Command bar

The centre of the browser. A floating palette in the middle of the window.

| Shortcut | Opens as |
|---|---|
| Cmd+T | New tab: empty input. On a blank new tab with nothing to go back to (a new window's first tab), the page picked opens in that tab, so no empty "New Tab" stays in the list |
| Cmd+L | Edit current URL: full URL, selected |

- Results, in one list, ranked by fuzzy match: **open tabs**, pinned ones included (switch,
  across the spaces of the window's profile; another profile's tabs stay out, as its history
  does) · bookmarks (by title or address; the folder they're in shown beside them) · history ·
  **commands** (“New space”, “Rename space”, “Next space” / “Previous space”, “Change space
  icon”, “Change space colour”, “Delete space”, “Rename tab”, “Tabs on top”, “New little window”,
  “Copy URL”, “New incognito window”, “Import from another browser”, “History”, “Downloads”,
  “Settings”, “Developer tools”; for the shown tab, when it is pinned, “Edit pinned link” and,
  once it shows another page, “Use current page as pinned link”; and “Allow ads on this site” /
  “Block ads on this site”).
- With nothing typed it lists the open tabs: this space's, then the other spaces'.
- The typed text's own rows lead the list: an address comes first, then “Search with ‹engine›”
  (the other way round for text that only may be an address, such as “node.js”). Other text puts
  “Search with ‹engine›” first, unless the best result is a strong match, such as a tab whose
  title begins with the text: then that result is first and the search second. A little window's
  bar always puts such a search first (section 8).
- Enter takes the top result; ↑/↓ moves; Esc closes and returns focus to the page.
- Opens in < 50 ms; it's a native/overlay view, not a page.
- It asks the search engine for no suggestions: what it lists is all on the device.

## 5. Spaces and profiles

- A **space** is a set of pinned and today tabs with a name, icon (emoji) and colour. There are 32
  icons to pick from (lb-core's `SPACE_ICONS`); new spaces take the first eight in turn. Icons are
  emoji only, not images: they show at the size of a letter and are stored as text.
- Switch: Ctrl+1…9, Ctrl+Option+← / → (on Linux Ctrl+Shift+1…9 and Alt+Shift+← / →:
  Chromium selects tabs with Ctrl+1…9 and Alt+1…9 there, and desktops switch workspaces with
  Ctrl+Alt+← / → and move windows between them with Ctrl+Shift+Alt+← / →), the footer's space icons, the command bar ("Next space",
  "Previous space"), or a **two-finger sideways swipe on the sidebar**, once per gesture and
  without wrapping around. The sidebar's contents slide in from the side of the new space and
  fade in; the page shows that space's last active tab. On the page itself the swipe stays
  **back / forward**, as in Chrome and Safari, and sideways-scrolling content keeps working.
- A **profile** is one set of logins, cookies and history. Every space uses a
  profile; several spaces can share one. Everyone starts with just the **default profile**, named
  **Personal** like its first space, so the concept stays out of sight until it's needed.
- The toolbar has no profile button: the space's icon is in the footer and beside its name
  already. Cmd+Shift+M, Chromium's shortcut for its profile menu, opens the ⋮ menu.
- **Spaces menu**: the macOS menu bar's **Spaces** menu and the ⋮ menu's **Spaces** submenu (on
  macOS and Linux) list every space in order, its icon and name (and its profile's, outside the
  default profile), the shown one ticked and Ctrl+1…9 beside the first nine; choosing one switches
  the window to it. Then **New Space…** and **Manage Spaces…** (Settings › Spaces). There is no
  Profiles menu: people switch spaces far more often than profiles, which are set up in Settings.
  A private window's menu has its one space.
- **Settings › Spaces**, next to Profiles in Settings' menu: every space in order under a header
  row (Icon, Name, Colour, Profile): a handle to drag it (focused, ↑ and ↓ move it), its icon, its
  name in place (underlined on hover and while typing), its colour as a row of swatches of the
  colours themselves, its profile, and Delete, in a column of its own, when its windows have
  another space to go to; **New space** opens the new-space dialog. On Android each space is a row
  with "Profile: ‹name›" below; tapping it offers rename, icon, colour, Move Up, Move Down and
  Delete, and **New Space** ends the list.
- **Deleting a space asks first** (the footer's menu, the command bar, Settings, Android's sheet
  and Settings): "Delete ‹name›?", as its tabs close in every window, pinned ones included.
- **A new space opens on the welcome page**, as the browser's first window does. ❌ Android: it
  has no welcome page (its first run is Chromium's own screens), so a new space opens empty.
- **Settings › Profiles** lists every profile, each with how many spaces it has and their names ("2
  spaces: 🏠 Personal, 💼 Work"), this window's marked, and **New profile**, which makes one with a
  first space of its name (a profile is reached through its spaces). A profile opens its own page,
  **Settings › Profiles › ‹name›**, where it is managed without switching to it: its name, its
  spaces (**Manage spaces** opens Settings › Spaces), **Import bookmarks and settings** into it,
  **All of this profile's settings** (search engine, passwords, extensions…, for another profile in
  a window of it) and **Delete**, which asks first, then deletes it with its spaces and their tabs,
  archived ones included (also those of spaces deleted before it), and closes its windows. The last
  profile, or one whose spaces are all the spaces there are, can't be deleted (lb-core's
  `can_delete_profile`). On Android each profile is a row with its spaces below; tapping it offers
  Rename and Delete; its Settings are those of its own window, so there is no settings or import
  entry per profile, and neither the first profile (Personal), which Android starts with, nor the
  profile of the Settings page itself can be deleted.
- **Order.** The spaces keep one order everywhere: the footer, the menus, Ctrl+1…9 and the
  swipe follow it. Drag a space's icon along the footer to move it; the others make room as it
  passes their middle, and it stays where it is let go (a drag isn't a click, so the window
  stays on its space). On Android, drag a space by its handle (☰) in the spaces sheet.
- Space menu (right-click its icon in the footer): **Rename…**, **Icon ▸**, **Colour ▸** (each
  colour shown as a swatch of itself, as Android's colour menus show it) and, when
  its profile has another space for the windows showing it to go to, **Delete “‹name›”**. A space outside the
  default profile shows a small 🔒 badge with the profile's name in its header, so it's clear its
  logins are separate. On the desktop a
  space's profile is chosen when it is made; on Android a space's options also move it to another
  profile (section 10).
- **New space** (the footer's ＋ menu, or the command bar) opens a small dialog: **name**, **profile**
  (an existing one, preselected to the current space's, or **New profile…** with its name, offered
  as "Profile 2", the way a new space is "Space 2") and **theme** (colour and icon); **Cancel** or
  **Create**. The name is focused, ready to type (on Android with the keyboard up). On Android the
  profile is a labelled row of chips under its own heading, the chosen one filled.
- The search engine belongs to the profile: spaces that share a profile share it. A new profile
  asks for its search engine the first time it opens, as first run does; one sync made, from
  another device's, doesn't (section 12).
- Spaces are browser-wide. A Chromium window belongs to one profile, so switching to a space in
  another profile brings that profile's window up in the same place and hides the current one.
- **Windows sharing a space** (desktop). A new window (File › New Window, ⌘N, a link's Open Link
  in New Window, Move Tab to New Window) opens on the space of the window it was opened from, and
  switching a window to a space another window shows does the same: the windows share the space.
  They show the same tabs, pinned and today tabs, in the same order, with the same names, links,
  groups and split views; a change in one window shows in the others. A new tab is the window's own
  until it shows a page (a new window starts with one), then it is in all of them. A tab's page is
  open in one window at a time: the other windows show it asleep, and showing it there brings the
  page over, as it was, while the window that had it shows another tab (as when a pinned tab is
  closed); while the page is on screen in the window in use, it comes over once the other window is
  used. Closing a tab closes it in every window; closing a pinned tab puts it to sleep, as alone. A
  tab dragged to another window's sidebar moves there, and the window it left shows it asleep. A
  window that leaves the space, or closes, leaves its tabs to the others, with the pages it had
  open (except when the app quits). The command bar lists a space's tabs once, and going to one in
  a space another window shows brings that window up. After a restart the windows share their space
  again.
- Each space keeps its tabs across restarts: the browser continues where you left off by default,
  and every window comes back on its space. Closing a window keeps its space's tabs too; closing
  all of a window's tabs leaves its space empty.
- Tabs of a space that isn't shown are frozen: their pages run no scripts or timers until the
  space is shown again. After a restart they aren't loaded until they are shown.
- A tab moves to another space with its menu's **Move Tab to Space ▸** (**Move Tabs to Space ▸**
  for the selected tabs) on the desktop, in place of Chromium's Move Tab to Another Window, and with
  **Move to Space** in the hold menu and the page panel on Android (section 10). Both list every
  other space. Into a space of the tab's profile the desktop moves the tab alive, as it is; a tab
  moved into another profile's space (on Android, into any space) opens there from its address, in
  that profile. It leaves its group and split view: a pinned tab goes after that space's pinned tabs,
  another after its today tabs. That space then opens, showing it (the first of several tabs
  moved): the window that shows the space comes up on it, or, if none does, the window it came
  from switches to the space (another profile's space opens in that profile's window). The
  desktop window it leaves keeps at least a new tab.

## 6. Tabs

- A link opened in a tab behind the page (Cmd+click or a middle click; on phones, a link's "Open
  in new tab") shows a short **"Opened in a new tab"** notice, since the new tab is out of sight:
  at the page's top right on the desktop, where macOS shows its notifications (left of an open
  Peek's buttons), and at the bottom on phones. It looks like a snackbar: a light surface (dark in
  dark mode) with dark text and **Show** at its end in the accent colour. A click on **Show** (on
  the desktop, anywhere on the notice) brings that tab up. It stays
  while the pointer is on it. A link in a Peek opened that way, a target=_blank one included,
  shows it too, above the Peek. A little window's links open their tabs in the window with tabs:
  a click on the notice brings that window up on the tab. Tabs the browser opens itself (a
  restore, a menu) don't, nor do a page's scripts, unless the script passes on the user's own
  Cmd+click (as Gmail's links do).
- **Pinned** tabs are the space's permanent set. Closing a pinned tab (Cmd+W, its ✕, the tab menu,
  a middle click) puts it to sleep instead of deleting it: it keeps its place, its page unloads, it
  is drawn faded, and clicking it loads the page again. The sidebar shows the tab used last
  instead, preferring tabs that are awake and tabs that aren't hidden in a collapsed group (a new
  tab if there is none). A sleeping pinned tab's button is "−", which removes it; closing it any
  other way while it sleeps removes it too, but a double click on "✕" only puts it to sleep. A page
  you have typed into may hold unsaved input, so it is asked first, as when a page is left: if it
  answers with "Leave site?", *Leave* puts the tab to sleep and *Cancel* leaves it open as it was;
  a page with nothing to ask sleeps at once. Of several closed together (a pinned group, selected
  tabs), the pages that ask do so one after another, and then those that may be left sleep
  together. A pinned tab in a split view closes as usual. A pinned tab that hasn't loaded since a
  restart or a space switch counts as sleeping.
- A tab that loads its page again when it is shown (a sleeping pinned tab, a tab restored at
  startup or by a space switch) asks the site for a newer version, as a reload does, rather than
  showing the copy it had, and gets its scripts and styles as a reload does too; its scroll
  position and form input come back. Offline it shows the copy it had. A page that was sent with
  a form (POST) is shown from the cache, so nothing is sent again.
- **Names.** Any tab can be renamed: the tab menu's **Rename Tab…** (or the command bar's "Rename
  tab", for the shown tab) opens the command bar on its name. The name replaces the page's title in
  the sidebar, the command bar and to VoiceOver, whatever page the tab shows; the command bar finds
  it by its name and by its page's title. Renaming it to nothing, or to the title the bar starts
  with, shows its own title again (the page's, or a pinned tab's link's, below). Names are kept across restarts, space switches
  and sleep. In a split view each tab has its own menu items.
- **Pinned links.** A pinned tab keeps a link, the page it goes back to: the page it showed when it
  was pinned, or, pinned while blank, the first page it loads. Closing a pinned tab that shows
  another page takes it back to its link: when it is clicked again it loads its link, also after a
  restart. While it is open its row follows the page it shows; asleep away from its link, the row
  shows its link's page title again, the page it goes back to (a name still wins). Its tab menu has **Edit Link…** (the command bar, on
  the link: typing an address sets it and loads it; Enter on anything else leaves the bar open),
  and **Use Current Page as Link**, enabled once the tab shows another page; the command bar
  offers the same for the shown tab. There is no "Back to Pinned Page": closing the tab does that.
  Unpinning drops the link; a drag that takes a pinned tab across "Tabs" and back keeps it.
- **Today** tabs are everything else, under the **Tabs** heading. They stay until they are
  closed, or until auto-archive takes them.
- **Auto-archive**: a today tab not used for a while closes and goes to the **archive**: after
  24 hours, 7 days (the default), 30 days or Never. It is one setting for the whole browser, the
  same in every profile and space (Settings → Spaces, *Archive unused tabs after*), asked once
  per browser (section 12: on its first run, or on the first window after the update that brought
  auto-archive), between the search engine and password manager questions ("Tidy up unused tabs?", the default chosen, with only *Use this*; the password
  manager comes last as it may end in an install prompt), and it follows sync with *Settings*, so
  every device of a group uses the same one.
  - *What goes*: a today tab not shown, on any device, for longer than the setting. A tab shown
    in a window, in a split view with the shown tab, playing audio, or whose page may ask "Leave
    site?" before it goes (it may hold unsaved input) is in use and stays, on every platform, and
    pinned tabs never go. A group goes as a unit, once none of its tabs has been used within the time, and comes
    back whole.
  - *The archive* keeps a tab for 30 days, then drops it (history still has it, if history is
    on). It syncs with *Open tabs and groups* (section 15): a tab archived on one device is in every
    device's archive, and restoring or removing it on one takes it out on the others. Deleting a
    space keeps its archived tabs; deleting a profile deletes its own (section 5).
  - *Archived tabs*, a list: newest first, under day headings ("Today", "Yesterday", "Mon 30 Nov");
    each row shows the page's title, site and space (on computers its icon too), and an archived
    group is one row with its name and tab count. It lists the tabs of the window's profile, also
    those of its deleted spaces; another profile's are in that profile's list. (One whose profile
    isn't known, as its space was deleted before the archive kept profiles, is in every list, and
    goes only after its 30 days or when it is removed.) Clicking a row restores it into its space,
    or the shown one if that is gone, as a today tab, a new tab with a new id (a group whole, as one
    group), and shows it; each row's ✕ removes it, and *Clear archive* empties only the list shown.
    The list updates while it is open: a tab archived, restored or removed meanwhile, here or on
    another device, comes or goes. On a phone, tapping a row that went meanwhile restores nothing
    and leaves the screen open. On computers it opens over the window, from the command bar
    ("Archived tabs"), the footer's space menu and the Spaces menu; on Android from *Archived tabs*
    on home's page panel (tablets: the ⋮ menu's Spaces ▸), a full screen.
  - Phones also get **Archive Now** on home's page panel: the today tabs of the space on screen
    go to the archive at once, except those in use (above) and their groups. A space that isn't
    open has none in use, so all of its today tabs go. Over the incognito tabs' page or an incognito
    new tab, where no space is on screen, it isn't offered.
  - The command bar and the phone's search screen find archived tabs too, marked "Archived";
    picking one restores it.
- **Bookmarks** are what you keep; pinned tabs are what you use. A bookmark is a saved link, not a
  tab: the profile's, the same in every space, and there may be thousands of them (an import
  brings the other browser's, section 13). They stay out of sight: saved with the address row's
  star (on phones, the page panel's **Bookmark** tile), found by typing in the
  command bar or the phone's search, and tidied in Chromium's bookmark manager (the ⋮ menu's
  Bookmarks; on Android, its Bookmarks screen). There is no bookmarks bar, no bookmark folder in
  the sidebar or on home, and no Favourites: pinned tabs are those.
- Drag to reorder pinned tabs, today tabs and groups. Dragging a tab across the middle of the "Tabs" heading pins or
  unpins it, live, and it can go anywhere in the other area, a group included; the right-click
  menu pins and unpins too. A tab group dragged across "Tabs" is pinned or unpinned whole.
  Dragging never opens a new window: a tab dragged past the sidebar stays in its window, and
  one dragged onto another window's sidebar moves into that window. A tab dragged out of a group
  leaves it; dropped between two groups, or between a
  group's tabs, it lands there (joining the group only when dropped inside it).
- **Split view** is Chromium's own: two tabs side by side in one sidebar row, also in a hidden
  sidebar slid in over the page; they stack only where the row is too narrow for two tabs, for an
  instant as the sidebar animates. Pinned or not, its tabs look like two tabs a small gap apart.
  The footer's ＋ menu (New split view) pairs the
  current page with a new tab; Chromium's tab menu adds more ways.
  **Drag a tab onto another tab** to pair them, as in Arc: hold the dragged tab over the middle of
  the other one for about 0.3 s, and that tab lights up; drop it there and the two become a split
  view, the tab you dropped onto on the left and the dragged one on the right, shown. Dragged past
  more quickly, a tab reorders as usual: it moves past another tab once it is over that tab's far
  edge, and dropped on a tab group's last tab from below, it joins the group as its last. Only one
  tab dropped onto one tab, both pinned (a pinned split view) or both not, neither already in a
  split view; Chromium's drag of a tab to the page's edge splits too.
- Middle-click or ✕ on hover closes. Speaker icon on tabs playing audio; click to mute.
- Ctrl+Tab / Ctrl+Shift+Tab cycle tabs in sidebar order.
- **Auto-PiP for any playing video**: switching away from a tab whose video is playing with sound
  pops the video out into a picture-in-picture window, on any site; coming back to the tab puts it
  back, and on computers so does the window's back-to-tab button, which also brings back the tab's
  space. "Away" is another tab or another space, and on computers also the window being covered,
  minimised, hidden or on another desktop (not switching app while it is still in view), on phones
  and tablets leaving the app, where the whole app shrinks into the picture-in-picture window, page
  and all, as it does for a fullscreen video (phones let no app open the video's own window once
  you have left it). Of several videos playing with sound, the largest shown pops out; a
  muted one never does. Incognito never pops a video out. A site can be blocked in its site info
  (*Auto picture-in-picture*). The setting is Chromium's own (Settings → Privacy and security →
  Site settings → *Auto picture-in-picture*), asked once per profile (section 12) after
  auto-archive's and before the password manager: "Pop out playing videos when you switch away?",
  *Pop out playing videos* chosen, with only *Use this*, on a new profile and on the first window
  after the update that brought auto-PiP. It follows sync
  with *Settings*, as the ads setting does.

### 6.1 Tab groups

Named, collapsible runs of tabs — Arc-style folders — among today's tabs or among the pinned tabs
(see *Pinned groups* below).

```
│ ⌄ 📁 Civic Pipelines        │      top mode:
│ ┃  ◦ deploy-staging (#8812) │      (● Civic Pipelines) [deploy-sta…][test-e2e…][build…]
│ ┃  ◦ test-e2e (#8807)       │                          ▔▔▔▔▔▔▔▔▔▔▔▔ group colour ▔▔▔▔▔▔
│ ┃  ◦ build (#8790)          │
│ › 📁 Google Sheets       3  │  ← collapsed: only the count (and the active tab, if inside)
```

**Making a group** — groups appear only when the user acts:
- Select tabs with ⌘-click / ⇧-click, then right-click → *Add Tab(s) to New Group*, or the Tab
  menu's *Group Tab*. The group starts with an editable name.
- Dragging a tab between a group's members joins the group; dragging it out leaves.

**Living with groups**
- **New Tab Group** (the footer's ＋ menu) makes a group with one blank placeholder tab; clicking it opens the command bar, and the chosen page opens in the placeholder, inside the group. That bar lists pages only (bookmarks, history, the address or search), not open tabs or commands, so a page that is also a pinned tab opens in the group rather than switching to the pinned tab. The placeholder closes by itself when another tab joins the group.
- Click the header to collapse / expand. A today group's menu (right-click the header, or its
  button on hover) has its name and colour, New tab in group, Move group to new window,
  *Pin Group*, Ungroup and Delete group. Deleting a group closes its tabs for good: it doesn't
  stay behind as a hidden saved group, and nothing reopens it.
- Pinning or unpinning a tab alone takes it out of its group, and so does moving it to another
  space (on Android).
- **Phones**: on home each group is a collapsible section (name, count) among today's cards, and
  a pinned group is one among the pinned rows; a thin line divides a group from the groups and
  loose tabs beside it. A tab's hold menu has *Add to New Group*, *Add to Group ▸* and *Remove
  from Group*. Holding a group's header gives its menu: a today group's *Rename Group…*, *Pin
  Group*, *Ungroup* and *Delete Group*; a pinned group's *Rename Group…*, *Unpin Group*,
  *Ungroup* and *Close Group* (*Remove Group* once its tabs all sleep). A phone shows no group's
  colour, so neither menu has one. A link's *Open in new tab in group* opens it behind the page,
  in the page's group, or, if the page has none, in a new group with the page. No row of the
  group's tabs shows over the bar: home shows the groups.
- **Android tablets**: holding a group's header in the sidebar gives Chromium's group menu (its
  name, colour and actions) with *Pin Group* added. The pinned tabs there are Chromium's, with no
  group headers, so a pinned group's tabs show as ordinary pinned tabs, as with tabs on top on the
  desktop, and they are unpinned one at a time.

**Pinned groups** — a group in the pinned area. Its tabs are pinned tabs: they stay, and closing
one puts it to sleep. It looks and works like any group: name, colour, collapsing and Ungroup are
the same. Its menu (right-click the header) has Rename Group, Colour, *Unpin Group*, Ungroup and
Close Group; a double click on the header renames it too.
- **Making one**: the same ways as a today group, with pinned tabs (select them, then
  right-click → *Add Tab(s) to New Group* or Tab → *Group Tab*); it goes where the first of them
  is, but never inside another group. Or pin a whole today group (drag it across "Tabs", or its menu's
  *Pin Group*). *Unpin Group*, or dragging it back across, makes it a today group again with the
  same name, colour and collapsed state (expanded if it holds the shown tab). A tab dragged into a
  pinned group from the today tabs is pinned on the way.
- **Dragging** a group by its header lifts it: its tabs fold away under the header, a picture of
  the group follows the pointer, and a line shows where it will land, never inside another group.
  A today group held above the middle of "Tabs" shows the same line. Esc puts a dragged tab back in the group
  it was in. A group's only tab, dragged, takes the group along; dropped inside another group it
  joins that one.
- **Close group** puts every tab in it to sleep, as closing a pinned tab does (a split view in it
  comes apart, as a sleeping tab can't be shown in one); the group keeps its place, name and
  colour. Once all its tabs are asleep the menu offers **Remove group** instead, which removes the
  group with its tabs.
- A hidden sidebar slid in over the page shows its pinned tabs and pinned groups as the shown
  sidebar does. With tabs on top, a pinned group's tabs show as ordinary pinned tabs, in order,
  and grouping pinned tabs there makes a today group, as Chromium does.
- Extensions see a pinned group's tabs as pinned tabs in no group (`chrome.tabGroups` lists only
  today groups).

**Real browser** — built on **Chromium's own tab groups** (`TabGroupModel` / saved tab groups), so
extensions (`chrome.tabGroups`) and session restore keep working; our sidebar sits on top. Pinned
groups are our own, on top of Chromium's pinned tabs, because Chromium can't group pinned tabs. A
new group starts in the Chromium group colour nearest its space's colour (a Blue space makes blue
groups, Teal makes cyan); the group menu changes it.

## 7. Peek (link preview)

- **Shift+click** a link, also one that opens a new page (`target=_blank`), in a normal or a little
  window. It replaces Chromium's Shift+click "open in new window", which we hardly need; the link
  menu's "Open Link in New Window" stays, and Alt+click stays "download link".
- Only the user's own Shift+click opens a Peek: a page can't open one with a script, even during
  a plain click. A page that handles the click itself (Gmail does) still opens a Peek: one whose
  script passes the user's Shift+click on to a link, or opens a window during it, popup sizes
  and all.
- The card grows from the click point while the whole window dims. Open, it runs from a margin at
  the top of the window all the way down to the window's bottom edge, and is a
  little narrower than the page area (about 8% off each side), with no toolbar of its own: just the
  page, its top corners rounded. With reduced motion the card fades in where it ends up.
- In the margin above the card, a small label with the page's site, so a page in a Peek can't pass
  for the one under it: the domain alone, without "www." (`kp.ru`), with the full URL as its tooltip. It isn't a button, so a secure page gets no icon; a page the
  address bar would warn about leads with its warning icon and "Not secure" or "Dangerous".
- Round buttons in a column to the right of the card, from its top: **Close**, **Open as tab** (the
  card expands into the page area and becomes a today tab next to the page it came from — the page
  is *not* reloaded — and the visit goes into history), **Open in split view** (the card moves
  into the right half and the page becomes a tab in a split view with the one under it; not offered
  when that one is already in a split view, or in a little window) and **Reload** (as ⌘R, which its
  tooltip names; as in a tab, it asks before a form is sent again). Esc, ⌘W or a left click on the
  backdrop also close it; Esc closes it even on a page that uses Esc itself (to close its own
  menu, say), as the page never gets it. A page that asks before it is left ("Leave site?") asks
  first; on Android closing the Peek doesn't ask, and nor does closing a tab that isn't pinned.
- **Find** (⌘F, ⌘G, ⇧⌘G) searches the Peek's page, in Chromium's find bar at the card's top right.
  Esc closes the find bar first, wherever the keyboard is, and the next Esc the Peek. The find bar
  closes when the Peek shows another page or its page becomes a tab.
- The window stays usable while a Peek is open: dragging the backdrop moves the window, and
  dragging it within 5 pt of the window's edge resizes the window from that edge (from both edges
  within 16 pt of a corner), with the resize pointer showing there. A click on the backdrop, near
  the edges too, still closes the Peek. In fullscreen the backdrop neither moves nor resizes. A
  hidden sidebar slides in *above* the Peek, as it does over the page (§2): the pointer on the
  window's edge (its left, or its right in a right-to-left language) slides it in over the
  backdrop, and the Peek gives that part of the window to it until it slides out; that edge
  therefore doesn't resize the window while the sidebar is hidden.
- Only one Peek per window. Shift+click inside it replaces its page. Other links in it that open a
  new tab or window open in the window, as from any tab (the popup blocker included); one that
  opens a tab in front first makes the Peek's page a tab, so the page that opened it stays. The
  Peek belongs to the tab it opened over: showing another tab hides it, coming back to that tab
  shows it again as it was, and it closes with that tab (closed, or moved to another window or
  space). A Peek opened over another tab replaces it.
- While a Peek is open, the page commands act on it: reload, stop, back, forward, zoom, find,
  Copy URL and print (its print preview opens over the Peek); view source, DevTools, the address
  (⌘L) and the like do nothing until it is a tab. The window's own commands (new tab, switch tab,
  ...) work as usual, and so do the keys that switch spaces: the Peek closes when its tab leaves the
  window with its space. A space of another profile comes up in its own window; the Peek waits with
  its tab, and is back, with the keyboard, when that window is. Over a little window the Peek stays,
  as the window behind is the one that switches (section 8).
- A page in a Peek has the ad blocker, the popup blocker, passwords and its dialogs (alert,
  confirm), as in a tab. It can't ask for permissions (camera, location, notifications, ...),
  sign in to a server or open another app, and it can't go fullscreen: those are refused until it
  is opened as a tab.

## 8. Little window

- ⌥⌘N, or the File menu's **“New little window”** (right after “New Incognito window”), opens the
  command bar (“Search or enter an address for a little window”); on Linux, which has no menu bar
  of its own, Ctrl+Alt+N does, or “New little window” in the ⋮ menu, right after the new windows; what you pick opens in a new
  little window. Also: a link's context menu **“Open Link in Little Window”**. A page's own popups
  (`window.open` with a size) are little windows too.
- A click on a little window's address, or ⌘L in it, opens the command bar holding that address
  (“Edit the address, or search”); what you pick opens in that little window. The command bar
  shows over the little window, as it does over any window it is opened in; ⌥⌘N in a little window
  shows it there too. Esc, or a click away from the command bar, closes it.
- The keys that switch spaces (section 5) work in a little window: the window its page would open in
  switches behind it, and **“Open in ‹space›”** follows, so they pick where the page goes. A space
  of another profile, where the page can't go, comes to the front in its own window. A private
  little window's do nothing, as there is one Private space, nor do any while no window with tabs
  of the little window's profile is open. On macOS the menu bar's Spaces menu does the same.
- **Links from other apps** (a mail link, `open <url>` in Terminal, a script running the browser
  with a URL while it runs) open each in a little window of its own, not in a tab of the main
  window, in guest or private mode when that was asked for or a policy requires it. Browser pages
  (chrome://, extension pages) still open as tabs; a script's command line that has one opens all
  its links as tabs.
- The command bar for a little window lists addresses, searches and history, not open tabs or
  commands: everything chosen there opens a page. Typed text that isn't an address is searched
  first: "Search with ‹engine›" leads, and history and bookmarks follow.
- A window over the window it opens from, as in Arc: 90% of that window's width and height, centred
  on it (without one, 90% of the screen), always on the screen; each new one a step down and to the
  right of the last while it fits. It has no sidebar, tabs or title bar: one row above the page,
  as in Arc, with the window buttons, then the address, **Copy URL**, and **“Open in ‹space›”**,
  which moves the page into the window showing that space, as its active tab, without reloading
  it. The label follows the space's name. Dragging the row moves the window.
- Several little windows can be open; ⌘W closes one. In the macOS Window menu each has a
  picture-in-picture mark beside its title, which browser windows don't.
- On macOS Chromium gives ⌥⌘N to "New Split Tab"; here a split view starts from a tab's or a link's
  menu.

## 9. Incognito

- Its own window, Cmd+Shift+N (or the command bar's “New incognito window”), in Chromium's
  incognito colours: no space tint.
- Its sidebar has one space, 🕶️ **Private**, and nothing to change about it: no other spaces, no
  New space in the ＋ menu, no space menu. Nothing in it is saved.
- It opens with the command bar up for a new tab, as Cmd+T does, and the page picked opens in its
  first tab.

## 10. Mobile (phones)

Same model as desktop — profiles, spaces, pinned and today tabs — arranged for one thumb.
Everything touched often sits in the bottom third. Built on Android; there is no iOS app yet.

```
┌──────────────────────────┐   ┌──────────────────────────┐   ┌──────────────────────────┐
│ 9:41               ▮▮ ◔  │   │ 9:41               ▮▮ ◔  │   │ 9:41               ▮▮ ◔  │
│                          │   │ PINNED                ▦  │   │                          │
│                          │   │  ▢ Calendar           ✕  │   │                          │
│          page            │   │ TABS                  ☰  │   │  recent tabs / results   │
│                          │   │ ┌────────┐ ┌────────┐    │   │  (best match lowest)     │
│                          │   │ │preview │ │preview │    │   │  ▢ Web browser — Wiki…   │
│                          │   │ └────────┘ └────────┘    │   │  ⌕ wiki — Search with …  │
│                          │   │                       ＋ │   │                          │
├──────────────────────────┤   ├──────────────────────────┤   ├──────────────────────────┤
│ 🏠 [🔒 github.com ⌃] ② ＋ │   │ 🏠 [Search or address] ② ⌃│   │ [⌕ wiki            ] Cancel│
└──────────────────────────┘   └──────────────────────────┘   └──────────────────────────┘
      page + bar                        home                          search
```

**The bar** (bottom by default, top in Settings) — space button (the space's icon on a disc of its
colour; on home, the space whose page is in view; 🕶 on a dark disc while the incognito tabs are
shown) · over a page, its domain with a ⌃ after it · tab count · **＋**. On home the domain's place
is the address ("Search or address"), and a ⌃ takes ＋'s place at the end, so the tab count stays
second from the end on every screen. There is no menu button: the
page panel holds the menu.
- Tap the domain (or ⌃), or **drag the bar up** → the **page panel** (below).
- Tap **＋** → search for a **new tab** in the space ("New tab in ‹space›"), or, over an incognito
  page, for a new incognito tab ("New incognito tab"): the tab is made only once something is
  picked, so Cancel leaves none behind. On home, tapping the address searches for one too. Over a
  page the page panel's domain opens the search on the page's address, to edit, and its pick opens
  in the shown tab. The input sits right above the keyboard, and results grow upward with the best
  match nearest the thumb. Tabs come first, nearest the input: with nothing typed the recent tabs
  (this space's, then the other spaces' of the window's profile), with text the tabs it finds by
  name, page title or address; then Chromium's suggestions (history, bookmarks, the search). For a
  new tab, "this space" is the space it is for. A search for an incognito tab lists no tabs, only
  Chromium's suggestions. A search left by showing another tab is over, as with Cancel; Shift+Enter
  opens a new tab, as there is no new window.
- **Swipe the bar sideways** → previous / next tab in the space, pinned first, then the others.
- Tap the tab count → **home**, over the page.
- Tap the space button → **spaces sheet** (as tall as its rows, a grab handle on top, as the page
  panel has): each space with its disc, profile and tab count (the
  shown one marked), to switch to; incognito tabs (how many are open; a tap shows their page of home, even with none);
  new space; managing spaces
  in Settings. Hold a space
  for its options (rename, icon, colour, **profile**, delete); drag its handle (☰) up or down to
  reorder the spaces.
- While reading, scrolling down **hides the bar completely**; scrolling up brings it back.
- **Load progress**: the line (section 2) runs along the page's edge by the bar, in the shown
  space's colour.

**Page panel** — a sheet from the bottom over the dimmed page, a grab handle on top, closed by
dragging it down, a tap outside it or Back. Over a page, from the top:
- a pill: **‹** back and **›** forward (faded where there is nowhere to go; both keep the panel
  open), the page's domain, after a lock if the connection is secure (tap: the search, on the page's address to edit), copy link, reload;
- tiles: **Pin** (filled while the tab is pinned, a tap pins or unpins it; off for an incognito
  tab), **Bookmark** (filled while the page has a bookmark; a tap adds one, or removes every
  bookmark of the page: renaming and folders are the bookmark manager's), **Find**, **Share**;
- the page's items: **Translate…**, **Zoom** (− the percentage +, per site as Chromium keeps it;
  off 100% its label adds "tap to reset", and a tap on it goes back to 100%), **Desktop site** (a checkbox; the page loads again), **Site
  settings** (the site's information: its connection, permissions, cookies and the Ads switch);
- the tab's own items, those of its hold menu, in sentence case: **Rename tab…**, for a pinned tab
  **Edit Link…** and **Use Current Page as Link**, **Move to space…** (when there is another
  space), **Send to device…** (section 15: a web page, with another device in the sync group),
  **Add to new group**, **Close tab** (red; for a pinned tab "Close tab (sleeps)", not red,
  as it goes to sleep); an incognito tab has Close tab alone. A name or link to edit opens in a
  prompt with its text selected and the keyboard up, the keyboard's Enter for OK;
- the ad blocker's line for a web page: "Ads blocked on this site", and under it "Problems? Allow
  ads in site settings", or "Ads allowed on this site"; a tap opens Site settings;
- the browser's own pages, a row of icons: **Incognito** (the search for a new incognito tab;
  Cancel and Back in it go back to the page or home it was chosen over, and leave no blank
  incognito tab behind), **Bookmarks** (Chromium's bookmark manager), **History**, **Downloads**,
  **Settings**.

On home, which shows no tab, the space's items: New tab, Archived tabs, Archive now (section 6;
not over the incognito tabs) and Import bookmarks…, then the row of icons.
No "new window" anywhere: a link's menu opens it in a tab (new, in a group, or incognito), and
incognito is tabs, never a window.

**Home** — the space's tabs, above the bar, whose address is its input: a new tab shows it in
place of Chromium's new tab page (no search box, no shortcuts), and doesn't list that new tab
itself. Over a page (the tab count) home marks no tab as the shown one and
the address is blank, saying "Search or address", with none of the page's security icon or
warning: tapping it searches for a new tab. Typing in the address searches as above, with the keyboard up, the address saying where a new tab
opens ("New tab in ‹space›", "New incognito tab") and **Cancel** at its end (it leaves the search,
as Back does): home steps aside while the search is up, and comes back when it is left that way;
what the search opens shows another tab, which takes home away. A sheet (the spaces sheet, a
Peek) opens over home, dimming it, and Back closes the sheet first. Showing another tab (picking one, or the incognito tabs) takes it away unless that
tab is a new tab too; picking a tab from a new tab's home closes that new tab. Over a page, Back
takes home away; on a new tab's home it closes that new tab and shows the tab shown before it (or,
with no other tab, leaves the app). One page per space; drag sideways to move between spaces. Nothing sits above the
tabs: the page's tint and the bar's space button say which space it is.
Opened over a page, home has that page's tab in view (for a collapsed group, the group's header),
scrolled to only if it isn't in view already; a new tab's home opens at the top.
Each page scrolls as one list: **Pinned**, then **Tabs** (every tab not pinned), both headings
shown even when their section is empty, so a tab can be held and dragged into either. Each section is
**rows** or **cards with page previews**, switched by the icon at the right of its heading
(pinned tabs start as rows, the others as cards; the choice is the same in every space). A row
or card has the site's icon (its initial until the favicon is known), its title and ✕, which
closes it as its menu's Close does, home staying up even when that tab was the one shown (but
closing the last incognito tab shows the regular tabs, with home gone). A row's ✕ is at its end; a
card has the top of its page above the icon and title, with ✕ on a small disc in the card's top
right corner (left in a right-to-left language), and, for a web page, its site without "www." under
them. A sleeping pinned tab is faded and its ✕ is a − (remove). Another space's page lists its
tabs as they are in the window that shows it or, if none does, as saved, the pinned ones asleep; ✕
and − work there too, and home stays on that page. A space with no tabs (blank new tabs aren't
kept, and a new tab's own home doesn't list that tab) shows, under its two empty headings, its icon,
"No tabs in ‹space›" and **＋ New tab** (in the accent), which does what ＋ does.
**Hold a tab** and it lifts: drag it to reorder, the others making room as it goes; into the other
section, it pins or unpins (it takes that section's shape, row or card, on the way), and held near
the list's top or bottom it scrolls the list. Let go without moving for its menu: pin / unpin,
rename, for a pinned tab Pinned Link ▸, move to space, the group items (section 6.1), close.
**With a keyboard or a screen reader**: home has the keyboard while it is up, and gives it to the
page as it goes; the page under it is out of reach of both, and closing tabs never moves to the
address. A tab moved or changed (pinned, say) keeps the keyboard and the screen reader; closed, the
next tab has them, or the last one before it. The arrows and Tab go through the tabs. A tab's menu
opens with Shift+F10 or Enter held, a mouse's right click, or the screen reader's long press. A
screen reader says which tab a ✕ or − is for ("Close ‹tab›", "Remove ‹tab›") and a group's name, how
many tabs it has and whether it is expanded or collapsed.
＋ floats over the tabs at the bottom end, a rounded square in the space's colour (incognito's purple on its page), and opens the search for a new tab in the space shown, as
the bar's ＋ does over a page; on the incognito tabs' page it opens a new incognito tab at once.
Only tab actions here; new spaces come from the spaces sheet; **Done** beside it
while no bar is laid out to dock to, as home then takes the whole screen.
**Incognito tabs** are reached from the spaces sheet: a page of their own (dark tint, its title
with "Close all" and its own rows / cards switch, ＋ for a new incognito tab; with none, its title over 🕶, "Nothing
you open here is saved." and **＋ New incognito tab**). While it shows, the bar is the incognito tabs': the tab
count counts them, the space button shows 🕶, and the address is blank, typing in it searching for
a new incognito tab (with none open, one is made first, to type in); Back over it shows the incognito tab shown last, or the space's tabs when none
is open. While incognito tabs are open, a notification in the notification shade asks "Close
incognito tabs?": a tap closes them all, and so does swiping it away, which Android 14 and later
allow. It stays as long as the tabs do, and closing them this way leaves the browser's windows as
they were, also behind another app. The first incognito tab asks for notification permission if the
app hasn't it, and the notification shows once it is allowed. It is in the phone's language, also
where the rest of our words are in English: in a language the website isn't in, it has Chromium's
words, "Close all incognito tabs", and swiping it away leaves the tabs open.
**A preview** is the top of the page as it was when the tab was last shown, in every space and after
a restart; a tab not shown yet, or that sync has taken to another site since, has its site's initial
in place of one. One that hasn't drawn yet as it is left, or shows an error, keeps the preview it
had. While a tablet's sidebar lists the tabs, which shows no previews, none are taken but as home
opens. Previews are saved on the device, in the app's own storage, never in a backup or in sync. One
is deleted with its tab; all of them when browsing history, cookies and site data, or cached images
and files are deleted; and a site's when its data is deleted, or a page of it is from history, here
or on another synced device. An incognito tab has none.

**Notification permission** is asked only when something needs it: the first incognito tab, a
download, whose progress shows in the notification shade, or a site you allow to send notifications.
For the first two, one question shows at a time, however often the download's progress changes and
whichever window is in front. After "No thanks" it is asked once more, a week later at the earliest,
then never again; a question that went away with its window wasn't answered, and is asked again. For
a site, Android's own question follows your *Allow*; if you refuse it, the site isn't allowed
either. An allowed site's messages come with no tab of it open too (web push, design.md §5).

**Pages** — Back is the system's back gesture. On the first page of a tab that a link or another app
opened, it closes the tab; a pinned tab stays open, and Back leaves the app. Switching space closes
the shown space's tabs and brings back the other's unloaded, each loading when it is shown; back
history isn't kept across a switch.

**Peek** — holding a link and picking **Preview page** opens our **Peek sheet**: a scrollable
bottom sheet, its header naming the site; its Reload button loads the page again, its open-in-tab
button opens it as a tab (no reload), and dragging it down, Back, its Close button or a tap beside
it closes it, without asking first.

**Tabs work as on desktop** (section 6): closing a pinned tab, with a keyboard's Ctrl+W too, puts it
to sleep and takes it back to its link, its row shows its link's title while it sleeps, and a tab's
hold menu has Rename Tab…, and for a pinned tab Edit Link… and Use Current Page as Link. The page of
a pinned tab that asks before it is left is shown with its question; once it is left, home or the
incognito tabs are back if the question took them away, in the window the tab was closed from.
Pinned groups are rows among the pinned tabs. Closed tabs can't be reopened: no Recently closed list
and no Undo after a close. A link opened in a new tab shows the "Opened in a new tab" notice
(section 6).

**Ads** — the blocker works as on desktop; the page panel's Site settings (or its ads line) →
Cookies and site data has the **Ads** switch next to third-party cookies.

**Profiles** — a space's options choose its profile, and the new-space dialog has the profile as
on desktop (section 5). Switching to a space in another profile shows that profile's own window
of tabs; on a phone the switch looks the same as any space switch.

**Tablets** — at 600 dp and wider (Chromium's tablet width: Android tablets, open foldables) the
**desktop sidebar layout** is used (section 2), over Chromium's own vertical tabs. The sidebar has
the desktop's zones: the title row (the sidebar toggle, back, forward, reload, and the menu at its
end), the address row (the site's info, a warning, "Not secure" or "Dangerous", for a page the
address bar would warn about, then the page's domain), the shown space (tap: the spaces sheet), the
"Pinned" and the pinned tabs as rows, the divider (always there), "Tabs" and today's tabs, and the footer at the bottom with every space,
centred as on the desktop, and ＋ in the corner (New space, then New tab, "New incognito tab" while
the incognito tabs are shown, and New tab group).
Nothing is above the page: it is inset 8 dp on every side with rounded corners and a soft shadow,
on the sidebar's colour, which the shown space tints (incognito tabs keep Chromium's colours); in
fullscreen the page has the whole screen. A tap on the address brings Chromium's address bar up
above the page with the address selected, as the desktop's command bar; it folds away again once
the page opens, and so does Find. ＋'s New tab and the menu's New tab and New
incognito tab bring it up empty for a new tab, which is made only once its search picks something:
while it is up no tab row looks selected, and closing it (its back arrow, or a tap on the page)
leaves no tab. A space with no tabs, a window with no room for the sidebar at all, or a desktop
window (whose toolbar holds the window's own controls), has Chromium's toolbar above the page
instead.

The **⋮ menu** is the desktop's, less what Android hasn't (new windows, extensions): New tab, New
incognito tab; Spaces ▸ (every space, New space…, Archived tabs), Autofill ▸ (Payment methods, Addresses and more), History ▸, Downloads, Bookmarks and lists ▸
(Add Bookmark or Remove Bookmark, the bookmark manager, Import bookmarks…), Delete browsing data…;
Zoom; Translate…, Find in page, Share ▸ (Share…, Print…, Add to Home screen); About Little
Browser, Settings. It has no icon row: back, forward and reload are in the title row, and page info
is the icon left of the address. A tab's own actions are its row's hold menu, as a tab's
right-click menu on the desktop: Pin or Unpin, Rename Tab…, Pinned Link ▸ (for a pinned tab: Edit
Link…, Use Current Page as Link), Move to Space ▸, Add to New Group, Close Tab. Holding a link gives
the phone's link menu, and its Preview page opens the Peek sheet as the desktop's Peek is laid out:
from a margin at the top down to the bottom edge, 8% narrower on each side than the page area (than
the whole window while the sidebar is hidden), centred on it, over the dimmed window.

The sidebar is 312 dp wide and can be dragged up to 600 dp by its edge; a drag never hides it. A
faint grip, mid-height just inside that edge, shows where to drag, and takes the space's colour
while it is dragged. **Hidden** (the toggle), nothing of it stays on screen but a grip in the
page's left margin, mid-height, in the space's colour: a swipe from the middle of the window's left
edge, or a tap on the grip, slides the sidebar in *over* the page, at its full width, and a tap on
the page slides it out, as does a tap on a tab, whose page it shows: a touch screen has no pointer
leaving the sidebar to say so. A tab's ×, a group's header, holding a row or dragging one leaves it
in. Nothing else on that edge slides it in, a pointer resting there neither.
The first time the sidebar is hidden, the grip nudges and a notice says "Swipe from the left edge
to show the sidebar"; later the grip only nudges. Slid in, the toggle's icon is the desktop's for
a sidebar that isn't shown (› then lines, where shown it is lines then ‹), and a tap on it keeps
the sidebar shown while the page makes room. For screen readers the grip is a "Show sidebar"
control. A window narrower than 780 dp has no room for the sidebar beside the page: it stays hidden
and slides in over the page. The load progress line runs just above the page, as on the desktop.
Windows narrower than 600 dp use the phone layout. There is no split view: no second window of a
profile is offered.

**Little window** — Custom Tabs for links from other apps (design.md §7.4): its one row above the
page has the address, Copy URL and "Open in ‹space›", which moves the page into the browser's
window on that space without reloading it. Chromium's own progress bar runs under that row.

## 11. Motion & responsiveness budget

| Thing | Budget |
|---|---|
| Hover / press feedback | Next frame |
| Command bar open | < 50 ms, no animation |
| Tab switch (loaded tab) | First paint < 50 ms, no animation |
| Space switch | 180 ms slide and fade of the sidebar's contents |
| Peek open / expand | 200 / 240 ms |
| Load progress line catching up / fading out | 200 / 250 ms |
| Sidebar show / hide | Chromium's own collapse animation |
| Easing | Peek: `cubic-bezier(.2, .8, .2, 1)` (fast out, soft landing); the others ease out; no animation > 300 ms |
| Reduced motion | Peek fades in where it ends up, and the load progress line jumps and disappears without a fade |

Animate only transform and opacity, so animations run on the compositor and never wait for page
work.

## 12. First run

Questions one after the other in dialogs over the first window: the search engine, auto-PiP's and
the password manager once per profile, and once per browser auto-archive (section 6), after the
search engine, and the lock (section 16), after auto-PiP; a window opened meanwhile waits for them,
and they wait for a locked browser to be unlocked.
"Not now" skips the search engine and password manager questions; the others can't be skipped.

**A profile sync made** here, from another device's, was set up on that device: a question whose
answer sync brings isn't asked. The search engine comes with *Settings* and, on computers, the
password manager with *Extensions*; with that kind turned off in *What syncs*, the question is
asked as for a new profile. On phones the password manager is Android's autofill service, which
doesn't sync, so a phone still asks it.

**A new setting is asked, never assumed.** A setting the user should choose, such as
auto-archive, is one of these questions, and is asked once whatever the answer. It counts as
asked only once it is answered: a window that goes first (closed, or on a phone recreated or
ended with the app) leaves it to be asked again. Until auto-archive's is answered nothing is
archived, and the answer runs the first pass at once. It isn't tied to
the first run: a browser set up before the release that added the setting asks it on the first
window after the update, as a new browser does on its first run. The question opens with the
setting's default chosen and only *Use this*: the default is an answer too, so there's nothing to
skip, and Escape or Back use the choice shown. Every feature that adds such a setting
asks it this way (lb-core's `setting_question`).

Before them, on the browser's very first run only (not for each new profile), and only if another
browser's data is on the Mac, the import dialog (section 13) opens by itself on its first step,
titled **"Bring your tabs and bookmarks from another browser"**, with a short introduction above
the list (it can bring tabs, bookmarks, history and more; pick a browser, then choose what comes
along; import is also in the command bar later). The list starts with the Mac's default browser
if it is one of those found; **Not now** (in place of Cancel) skips it. The questions follow
once the
dialog closes and the extensions it installs are in, so spaces and extensions brought from Arc or
Chrome are already there. A password manager installed by the import counts as installed. A
window opened meanwhile waits for all of it, as for the questions.

Closing the window, or quitting, while one of these is open closes it and ends the questions in
that window: none of the rest opens over a closing window or while the app quits. A question not
yet asked comes the next time a window opens; the import offer doesn't, as it is only made on the
very first run. A window that was waiting goes on with its own questions.

1. **Search engine.** There's no default; the user picks one (design.md §5). Until they do, a
   search from the command bar brings the choice back.
2. **Auto-PiP.** "Pop out playing videos when you switch away?", with *Pop out playing videos*
   chosen and only *Use this* (section 6).
3. **The lock.** "Lock Little Browser when you're away?", with *Don't lock* chosen and only *Use
   this* (section 16).
4. **Password manager.** Little Browser has no password manager of its own (design.md §7.8), so
   it offers one as an extension: 1Password, Bitwarden or Proton Pass, in alphabetical order, each
   with one line about it. Picking one shows Chromium's install prompt with the extension's
   permissions, and it installs from the Chrome Web Store. If the store can't be reached, a
   message says so and the question comes back the next time a window opens. The question is
   skipped if one of the three is already installed and isn't asked again; any extension can be
   added from the store later.

**On phones** the questions are full screens, one after the other, once the window is up
after Chromium's own first-run screens. The search engine screen offers the same engines and has
no "Not now": Chromium's default engine stands in until one is picked, and the question comes back
until then. Android's password-manager screen offers the same three as Android's autofill service:
picking one opens its Play Store page if it isn't installed, then Android's autofill picker, and
the browser fills forms through that service. There is no import offer at first run: other
browsers' data can't be read on a phone (section 13's bookmarks file can be imported later).

## 13. Import from another browser

Opened from first run (section 12), the command bar ("Import from another browser"), the app
menu's "Import Bookmarks and Settings…" and Settings' "Import bookmarks and settings" (also the
address chrome://settings/importData), which all open the same dialog over the window. From a
private window it opens over a normal window of the same profile, because what is imported is
kept; guest windows import nothing.

**Sources** — only browsers found on the computer are listed, each once, the default browser
first. On Linux a browser can be installed more than once (the distribution's package, a Flatpak,
and for Chromium a Snap), each with its own data: each install with data is listed, and when a
browser has more than one, the others are named by where they come from ("Chrome (Flatpak)").

- **Chrome-family browsers**: Brave, Chrome, Chromium, Edge, Opera, Vivaldi, with their
  profiles, under the names the browser gives them.
- **Arc** (macOS), with its spaces. If its sidebar file can't be read (an Arc update changed it, or it is
  cut short), it is listed with its profiles instead, as a Chrome-family browser, and the dialog
  says its spaces couldn't be read.
- **Firefox**, with its profiles.
- **Safari** (macOS), when Little Browser has Full Disk Access, which reading its bookmarks needs. Without
  it Safari isn't listed, and the dialog says how to export from Safari instead (File → Export
  Browsing Data to File).
- **A Safari export file…** (the `.zip` that export makes) and **a bookmarks file…** (HTML, which
  every browser can export). Both open a file picker.

**What comes along**

| | Chrome-family | Arc | Firefox | Safari | Safari export | Bookmarks file |
|---|---|---|---|---|---|---|
| Spaces and profiles | ✅ | ✅ | — | — | — | — |
| Open tabs | ✅ | ✅ | — | — | — | — |
| Bookmarks | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| History | ✅ | ✅ | ✅ | — | ✅ | — |
| Search shortcuts | ✅ | ✅ | ✅ | — | — | ✅ |
| Addresses | ✅ | ✅ | — | — | — | — |
| Extensions | ✅ | ✅ | — | — | — | — |
| Cookies (stay signed in) | opt-in | opt-in | — | — | — | — |

Passwords and payment cards never come along, even when a source has them: passwords are the
password manager's job (design.md §7.8), and its own import takes them.

**The dialog**

1. **From:** the browsers, each with its own app icon, then the two file choices, none picked
   until the user picks one (back from step 2, the one picked before), and **Next**, which needs
   a pick. Opened by itself on first run it has the introduction above the list
   and **Not now** in place of Cancel (section 12).
2. **Import from ‹browser›**, with **Back** to pick another:
   - **Profiles** (Chrome-family browsers, Firefox) or **Spaces** (Arc), each a checkbox, all
     ticked. An Arc space outside Arc's default profile shows its profile's name ("Work —
     Client"), and an Arc profile with Favourites but no space is listed as its "Favourites"
     space. A browser with only one profile or space lists none.
   - What the browser has, as checkboxes, each with an icon, all ticked except **Stay signed in
     (cookies)**, which comes first so it isn't missed. For
     Chrome-family browsers and Arc, spaces, profiles and tabs are one checkbox, **Spaces,
     profiles and tabs**. Under **Stay signed in (cookies)** a line says that macOS will ask to
     let Little Browser use "‹browser› Safe Storage" from the keychain, once for all its
     profiles; on Linux, that the keyring may ask to be unlocked first. While saving addresses is off (the default, design.md §7.8), **Addresses** is
     unticked and greyed out, with a line under it saying where Settings turns it on.
   - **Import** needs at least one profile or space and one item ticked. For the two file
     choices it opens a file picker first.
3. **Import.** "Importing from ‹browser›…": for a Chrome-family browser or Arc, the ticked items
   each with a spinner that turns into a check as it comes over. Then a summary ("812 bookmarks, 12,400 pages of
   history, 3 spaces, 41 tabs"). Anything that couldn't be read is named with the reason, and the
   rest still imports.
4. **Extensions**, when ticked: the source's extensions from the Chrome Web Store, each with a
   checkbox, ticked unless it was turned off in the other browser (by the user, or by the browser
   when an update asked for more permissions), and **Install** or **Skip**. When they go into several profiles they are
   grouped under each profile's name, in the order the profiles were imported. Extensions already installed aren't listed, and each comes once per profile; ones
   not from the store are counted ("2 aren't from the Chrome Web Store"). Install adds them from
   the store one after another without asking again: ticking them is the consent, as they were
   already installed in the other browser (Chrome adds synced extensions the same way). A line
   under the heading, above the list, says so. Their settings and data don't come along.

A long step (many profiles, many extensions) scrolls inside the dialog, which keeps its title and
buttons in view.

The other browser can stay open: Little Browser reads copies of its files. Firefox is the
exception, because it locks its profile, so Chromium's own prompt asks to close it first. If a
copy can't be read because the browser was writing it, the dialog asks to quit that browser and
try again.

**Where things go**

- **Profiles.** With **Spaces, profiles and tabs** ticked, each source profile maps to a profile
  here: the browser's default profile (Arc's, or a Chrome-family browser's "Default" folder) to
  the default profile, each other one to the profile with the same name, made if there is none
  (if the default profile was deleted, the current profile stands in for it). Its bookmarks,
  history, search shortcuts, addresses, extensions and cookies go into that profile. Unticked, no
  space or profile is made, no tabs come, and every ticked profile's data goes into the current
  space's profile. Firefox's profiles, Safari and the two files always go into the current
  space's profile.
- **Arc.** Each ticked Arc space becomes a space with its name, its emoji (a space with a symbol icon gets
  the next of our icons, as a new space does) and the nearest of our colours. Its pinned tabs become pinned tabs in the same order, and its
  pinned folders become pinned groups in place, with their names, starting in the group colour
  nearest the space's colour. A folder inside a folder adds its tabs to the outer folder's group,
  in place, and its own name is dropped; a folder with no web pages is left out. Its
  unpinned tabs become today tabs, and its Favourites become pinned tabs at the top of the first
  ticked space of their profile. An Arc profile's data comes along when one of its spaces is
  ticked.
- **A Chrome-family profile** becomes a space with the profile's name in its profile here,
  holding its open tabs: pinned as pinned, the rest as today tabs, and tab groups stay tab groups.
- **A space whose name is taken** gets a number ("Work 2"), except that an empty space with the
  same name and profile is filled instead. So Arc's "Personal" fills the empty first space at
  first run.
- **Imported tabs sleep** until clicked, like tabs after a restart (section 6), and imported
  tab groups, pinned or not, come collapsed, so a big import doesn't fill the sidebar.
- **Bookmarks** keep the source's tree: its bookmarks bar, other bookmarks and mobile bookmarks
  go into the same places here, not into an "Imported" folder. A folder with the same name in the
  same place is merged into, and a link already in that folder isn't added again, so importing
  twice adds only what is new. The command bar finds them (section 4).
- **History** keeps its visit times and counts. A page comes once, and only when it is new here
  or its last visit is newer than the one history has, so importing twice adds nothing; the
  summary counts the pages added. Only web pages (`http`, `https`) visited in the last 90 days
  come along, since history keeps nothing older.
- **Search shortcuts** are the site searches the user added in the other browser (keywords such as
  `w` for Wikipedia; in Firefox, bookmarks with a keyword; in a bookmarks file, those with a
  SHORTCUTURL), not its built-in engines, and the default search engine stays the user's own
  choice (section 12).
- **Cookies**, when ticked: the source's cookies that haven't expired, except partitioned ones.
  If macOS's keychain prompt is declined, everything else still imports and the summary says
  cookies were skipped. On Linux the key is in the desktop's keyring (GNOME Keyring or KeePassXC,
  through the Secret Service; KWallet on KDE), which may ask to be unlocked, or there is none for
  a browser run without one: its cookies then still import, but the ones it wrote with a keyring's
  key, while the keyring is locked, its prompt dismissed or not there, don't, and the summary says
  how many couldn't be decrypted.

Importing the same source again adds its spaces and tabs again; bookmarks and history merge as
described above.

Mobile has no import dialog: a bookmarks file can be imported from home's page panel, **Import
bookmarks…** (Android's file picker); its bookmarks merge as above, and its keyword searches
become search engines.

## 14. What we leave out of Arc

Boosts, Easels, Notes, Library media view, AI features, accounts, Air Traffic Control (rule-based link
routing), right/bottom tabs. Candidate for later: link routing rules.

## 15. Sync

Sync is off until turned on in **Settings → Sync** (on macOS a dialog, opened from Sync in
Settings' menu, after Spaces, or the command bar's *Sync*; on Android a Settings page, last among
the basics). How it works and why our servers can't read it: [design.md](design.md) §8.

- **What follows you**: profiles, bookmarks, spaces in their order, and each space's pinned tabs,
  pinned groups, today tabs and today groups in the same places and the same order, with their
  names, colours and links. A device that joins brings its profiles along: one with the same name
  as one the others have ("Personal") becomes that profile, and a space with the same name as one
  of the others' in that profile becomes that space, their tabs together. Closing a tab closes it
  on every device, as closing it there would (closing is final, section 1); a tab auto-archive
  took goes into the archive (section 6), which follows with the open tabs, so it can come back
  from there. Pinning or unpinning a tab moves it between the pinned and today tabs everywhere.
  Blank and new-tab pages don't sync, and incognito never does. Auto-archive goes by a tab's last
  use on any device, so it doesn't take a tab you use on another, and it keeps a phone's many
  tabs from filling a computer's sidebar. Also: addresses (while Little Browser saves and fills
  them), the last 30 days of history, and on computers the extensions from the Chrome Web Store,
  which install on the others. Everything syncs until turned off in *What syncs*.
  A profile made, renamed or deleted on one device is on the others too; deleting one deletes it,
  with its spaces, archived tabs, logins and history, on every device (Android keeps its first
  profile, which stays as a profile of its own). Each profile's search engine, whether sites can show ads and the
  sites where ads are allowed or blocked follow it too, as do whether playing videos pop out and the
  sites where that is allowed or blocked (section 6), and so does auto-archive's setting (section
  6), which is the browser's: a change on one device changes every device's; a device that joins takes the others'
  search engine. Other settings stay on each device. What a tab shows now, whether it
  sleeps, which tab is shown, split views and whether a group is collapsed stay on each device: a
  tab that follows a link on one device stays the same tab on another, on the page it shows
  there, and a link never closes or moves a tab. A window whose last tabs are closed on another
  device stays open, with a new tab. A tab new from another device comes asleep at
  its link, and a group new from another device comes collapsed, as an imported one does
  (expanded if it holds the shown tab), and a collapsed group a synced tab joins stays collapsed
  unless that tab is the one shown. Everything is end-to-end encrypted on the device before
  it leaves.
- **Send to ‹device›**: on a computer, a tab's menu and the command bar offer "Send to ‹MacBook›"
  for each other device of the group; on Android, the page panel's *Send to device…* and a tab's
  hold menu (on tablets, its sidebar row's) list them. Every
  device is offered, whatever its switches, for a web page (not the browser's own pages). The page
  opens on that device when it next syncs, as a background today tab, asleep, at the end of the
  space it was sent from (the shown space, if that device doesn't have it), with a **"From
  ‹MacBook›"** notice like "Opened in a new tab" (section 6), whose **Show** brings it up,
  switching to its space if no window shows it. A device that already has the tab showing that
  page (it mirrors open tabs) only shows the notice, which brings that tab up; its tab showing
  another page (open tabs sync leaves each device's page alone) doesn't count. It is how a page reaches a device
  that doesn't mirror; a device with sync off can't send or receive. A page that comes while no
  window is open isn't lost: it goes into its space's saved tabs (the first profile's first
  space's, if this device doesn't have that space) and shows when the space next opens. One that
  comes before a window has restored its tabs opens once it has. On a computer, a page sent to a
  space no window shows right now (a window keeps its tabs while showing another) is there when
  the space shows again.
- **Turning it on**: the dialog says what syncs and where devices meet, Little Browser's servers
  ("End-to-end encrypted: we can't read it. Nothing to set up."), and *Turn on sync* starts a
  group with this device in it. Then Settings → Sync shows, offering a recovery phrase first:
  "Sync is on. Make a recovery phrase now? Without one, losing all your devices means losing what
  you synced. You can make one later in Settings → Sync.", with *Make a recovery phrase* (at the
  top of the *Sync* tab on a computer; on a phone, in place of the phrase's usual words). There
  is nothing to decline: leaving the page leaves sync on, and the phrase can be made later.
- **Recovery phrase**: 24 words (design.md §8.7), shown numbered with "Write these 24 words down,
  in order, and keep them somewhere safe. If you lose all your devices, they get back what you
  synced on a new one. Anyone who has them can read it, so don't share them or keep them on this
  computer." ("phone" on a phone) and *I wrote them down*. Settings → Sync has a *Recovery phrase*
  section, a card: without one, a warning sign, *No recovery phrase yet* and "Without one, losing
  all your devices means losing what you synced. Making one takes a minute: you write down 24
  words.", with *Make a recovery phrase*; with one, a tick, *You have a recovery phrase*, "If you
  lose all your devices, it gets back what you synced on a new one.", *Make a new
  phrase* ("Make a new recovery phrase? The one you have stops working.") and *Remove the phrase*
  ("Remove the recovery phrase? It stops working, and losing all your devices would mean losing
  what you synced."). The phrase belongs to the group, so any of its devices shows whether there
  is one. Removing a device ends the phrase too, since whoever has that device could have made it
  (design.md §8.7). While it is made the page says so ("Making a recovery phrase…" on a phone,
  "Loading…" on a computer), with no button. A phrase made while no page showed it (the page was
  closed or left meanwhile) is kept, and the page has *Show the words* when it opens again, unless
  the phrase has ended since; once its words have been drawn they count as shown and aren't kept.
  Making one, and showing the words of one made meanwhile, asks for the device's unlock first, and
  the card says where and when the phrase was made (section 16). When none could be made, it says so
  ("No recovery phrase was made. Little Browser's servers may be out of reach: try again in a
  moment.").
- **Restoring**: with sync off, Settings → Sync asks "Lost all your devices?" and *Use a recovery
  phrase* takes the 24 words ("The first four letters of each word are enough."), with *Restore*:
  "Restoring…" (with *Cancel*), then the Sync page, its status card following the first sync as it
  brings everything the group synced, and the devices, this one among them. Restoring never replaces
  this device's data: what it has stays and goes up with the group's. Words that aren't a phrase, a
  phrase that opens nothing ("That phrase doesn't open anything on Little Browser's servers. It may
  have been replaced by a newer one or removed, or a device was removed from sync since.") and
  servers that can't be reached each get a sentence saying so.
- **Adding a device**: *Add a device* shows one code at once, on every platform: 8 digits ("1234
  5678"), with "On the device to add, open Settings → Sync, choose Join with another device and
  type this code:". Making it takes a few seconds ("Making a code to type…"; on a phone the dialog
  shows at once with that line in place of the digits), and a copy button next to it puts it on
  the clipboard ("Copied"). "The code works once, for 10 minutes." When a device answers the
  code, this one asks "Add ‹device› to sync?"; *Cancel*, or saying no, stops it. Digits typed
  wrong stop the code ("The code was typed wrong on the other device…"), and so does running out
  ("The code stopped working before a device used it…"). A device whose Little Browser is too old
  to sync with the group isn't added ("The other device has an older Little Browser, which can't
  sync with your devices. Update it there…"). Each says so, with *Show a new code* on a computer
  (on a phone, *Add a device* again).
- **Settings → Sync** once it's on comes in three parts, so a long list of devices stays easy to
  read. On a computer they are tabs along the top of the page: *Sync* (shown first), *Devices*
  and *What syncs*; the tab chosen stays chosen while the page is open. On a phone the page is
  *Sync*, with a row for *Devices* and one for *What syncs* that each open a page of their own.
  *Sync* starts with a status card: an icon, a headline and a line under it. Between checks it
  says *Up to date* with a tick and when this device last synced ("Last synced 5 minutes ago",
  "Last synced just now"), or what's wrong with a warning sign (*Can't reach Little Browser's
  servers*, *Out of room on Little Browser's servers*, with what happens to changes meanwhile).
  Sync just turned on, joined or restored, with no check yet, says *Syncing…* and "Not synced
  yet" with a moving bar. While a check runs it says *Syncing…* with a spinner, a bar and what the check is doing, step
  by step, so a long sync never looks stuck: "Checking for changes", "Getting changes from your
  other devices · 12 of 40" (the bar filling as the files are read), "Sending this device's
  changes" ("phone" on a phone), "Finishing" (the bar moving where there is no count). The first sync after joining,
  restoring or turning sync on adds "You can keep browsing; it carries on in the background."
  Under it all, with a lock, the route: "End-to-end encrypted, through Little Browser's
  servers". Then the recovery phrase's card (*Recovery phrase* below), and at the bottom, under
  a line and quieter than the rest, *Turn off sync on this device* ("Everything stays on this
  device; it stops syncing.") and *Join another group* ("Leave the devices this one syncs with,
  then join others with their code."), each with what it does under it; on a phone under a
  *This device* heading, with icons and the phone's words ("Everything stays on this phone; it
  stops syncing.", "Leave the devices this phone syncs with, then join others"). Things to press look pressable: buttons are filled or
  tinted, rows that open or do something carry an icon, and text that only informs is set
  apart in the cards. *Devices* has the devices (name and
  "(this device)", then the platform and when each last synced on one line, "macOS · Last synced
  5 minutes ago", on every platform, and in plain words a device away for 90 days or one whose
  clock is wrong), each on one row with its buttons on the right, and *Add a
  device*. A question the page asks (*Rename*, *Remove*, a code to type and the rest) answers on
  one row: its main button filled, with *Cancel* (or *Back*) outlined beside it, on a computer at
  the row's right end, Cancel first. On a computer it has no *Done* under it; *Done*, which closes the page,
  shows only on the page itself. While a device is being added, or this one joins or restores,
  the way out is *Cancel*, which says it stops that, never *Done*; the moment of adding after
  *Add*, "Leaving…" and making a recovery phrase have no button at all. Why adding, joining or
  restoring didn't work stays on the page until it is answered, whatever sync does meanwhile; the
  page clears a join or add result once you leave it. *Rename*, on every device in the list (on a phone, tapping its row), takes a name such as "My
  work laptop" ("Name this device, such as "My work laptop". Every device in the group shows the
  name."), with *Save*, the main button, and *Cancel* beside it: up to 40 characters, spaces trimmed, and a name with nothing in it isn't
  saved. A device starts with the name its user gave it: on a Mac the Computer Name in System Settings › General › About ("Sam's MacBook Pro", its host name if it has none), on a phone its own device name (its model if it has none). On a phone, another
  device's row also has *Remove…*. *Remove* asks "Remove ‹device›? It keeps what it already synced but gets nothing new. If it was
  lost or stolen, erase it with Find My or Find My Device. If you have a recovery phrase, it stops
  working: make a new one afterwards."; the phrase's card then says there is none, on every
  device. *Turn off sync on this device* keeps everything here, and on the group's last device also
  deletes the group's files from our servers; when the browser quits before that is done, it goes on
  at the next start. When the servers can't be reached, it says so; changes wait on the device. When
  the group's data has run out of room on the servers, it says that instead ("Your synced data has
  run out of room on Little Browser's servers…"), and changes wait the same way.
- **What syncs**: a switch per kind on this device, each on until turned off: *Bookmarks*,
  *Spaces and pinned tabs* (spaces, their pinned tabs and pinned groups), *Open tabs and groups*
  (today tabs, today groups and the archive), *Settings*, *Addresses*, *History (the last 30
  days)* and, on computers, *Extensions* ("Profiles always sync. What you turn off
  stays as it is, here and on your other devices."). Profiles have none: every other kind is kept
  by profile. A kind turned off stops syncing on this device only; turned on again, it catches up
  as if this device had been offline: what was changed, closed or deleted here meanwhile goes to
  the others, and what they changed, closed or deleted comes here. A device with *Open tabs and groups* off,
  such as a work laptop, keeps its today tabs and its archive to itself and sees none of the
  others'; its spaces, pinned tabs, bookmarks and settings still sync.
- **Joining from a phone**: with sync off, Settings → Sync says to choose *Add a device* on the
  other device and type the code it shows, and *Join with another device* asks for it ("On a
  device that syncs, open Settings → Sync and choose Add a device. Type the 8-digit code it
  shows."), with *Join* and *Cancel*. *Join* says "Joining… On your other device, choose Add to let
  this one in." (with *Cancel*) until the other device answers *Add*, then shows the Sync page,
  its status card following the first sync as it brings the group's data. A
  code that ran out or was used, or that the other device said no to, a code that didn't work
  ("That code didn't work…", also for something typed that isn't a code), servers that can't be
  reached, or a phone that already syncs each get a sentence saying so and what to do.
- **Joining from a computer**: with sync off, Settings → Sync asks "Already
  syncing on another device?" and *Join with another device* asks for the code: "On the device
  that syncs, open Settings → Sync and choose Add a device. Type the code it shows:", with a field
  for the 8 digits, *Join* and *Cancel*. *Join* says "Joining… On your other device, choose Add
  to let this one in." until that device answers *Add*, then shows the Sync page, its status card
  following the first sync. A wrong code says
  "That code didn't work…", and so does something typed that isn't a code; a code that ran out, or that the other device said no to, says "The
  code stopped working before this device was added…"; servers that can't be reached get a
  sentence saying so. A computer joining a group of phones types the 8 digits a phone shows.
- **What happens to what's on the device**: a device that joins with data of its own (more
  profiles or spaces than a new browser, bookmarks, pinned tabs or an archive) first asks "What
  happens to what's on this device?" (on a phone, "… this phone?"): *Keep it and add it to the
  group* ("Spaces and profiles with the same name become one; bookmarks and tabs are added.") or
  *Replace it with the group's* ("This device ends up with what the group has. A profile the
  group doesn't have stays, with everything in it."), with *Cancel*. Replacing asks once more:
  "Delete this device's bookmarks, spaces and tabs that the group doesn't have? This can't be
  undone." (*Replace*, *Back*). Then comes the code, as above; a code that didn't work keeps the
  answer for the next try. A new browser just joins, keeping what it has. With sync already on, a
  code is refused at once, without this question: the device already syncs (*Join another group*
  leaves first). Settings, whichever
  was chosen, take the group's values where the group has them; saved passwords, cookies and
  downloads never sync, so neither choice touches them.
- **Joining another group**: with sync on, Settings → Sync has *Join another group*: "Leave the
  devices this one syncs with and join another group? Everything stays on this device. If it is
  the group's last device, the group's files are deleted from our servers." (*Leave and join*,
  *Cancel*; on a phone *Leave*). The device leaves its group as *Turn off sync* does ("Leaving…"),
  then joins as above: on a computer the question and the code follow at once; on a phone the
  page says to type the other group's code.
- **A removed device** says "This device was removed from sync", keeps its data and can turn
  sync on again as a new device.
- **A device whose group is gone** (it hadn't synced for over a year, and the group's files were
  deleted meanwhile, design.md §8.8) says "This device hadn't synced for over a year, and its sync
  group is gone. It keeps what it synced. Turn sync on to start again, then add your other devices."
  It keeps its data and turns sync on as a removed device does. A device back after more than a year
  in a group that still exists takes the group's copy of everything in place of its own, as joining
  to replace does, and keeps what was made on it meanwhile.
- **When it syncs**: every 2 minutes while the browser is in use, every 30 minutes when idle, soon
  after a change, on coming to the front, and on opening Settings → Sync. When the servers can't
  be reached it tries again after 15 seconds, a minute and 5 minutes, then every 30 minutes. After
  adding a device, the new one shows in the list within seconds.

---

## 16. Device unlock

Some things ask first that whoever holds the device can unlock it: its fingerprint or face, or
what the system offers in their place, the phone's PIN, pattern or password, or the Mac's password
(on a Mac also an Apple Watch). The system asks, in its own dialog; Little Browser has no PIN of
its own and never sees any of them. How it is built, and what it does and doesn't protect against:
[design.md](design.md) §7.14.

**Before a recovery phrase** (section 15). *Make a recovery phrase* and *Make a new phrase* ask for
the unlock each time, however recent the last one: "make a recovery phrase" is the reason the Mac's
dialog gives. Making a new one asks its own question first, then for the unlock.
- Cancelled or failed, nothing was made, an older phrase still works, and the page is as it was,
  with no message: the button is there to try again.
- A phrase made while no page showed it asks again before its words show: its card says "Your
  recovery phrase is ready." with *Show the words*.
- The words are in no screenshot on Android, nor in Recents' picture.
- *Remove the phrase* doesn't ask: it lets nobody read more.
- A device with no password or screen lock has nothing to ask for, so the phrase is made without:
  whoever holds such a phone could set a lock and pass it. The other devices' notice still comes.

**Before adding a device** (section 15). *Add* in "Add ‹device› to sync?" asks for the unlock, as
that is what lets the device in: the 8 digits alone open nothing, so showing them doesn't ask. "add
a device to sync" is the reason the Mac's dialog gives.
- Cancelled or failed, the question stays, with *Add* to try again, until the code's 10 minutes are
  up. The new device says "Joining…" meanwhile.
- Without a password or screen lock it is as for a phrase: the device is added, and the notice
  comes.
- *Remove* on another device doesn't ask: it takes something away from that device, and gives
  nobody anything. A device added and removed again before the others next sync leaves no notice.

**Before joining another device's sync, or restoring from a phrase** (section 15). What this device
has goes to the group it joins, so *Join* and *Restore* ask first too: whoever holds it could
otherwise send everything in it to a group of their own. "sync this device's data" is the reason
the Mac's dialog gives. Cancelled or failed, the digits or words typed stay, to try again. Turning
sync on, which gives nobody else anything, doesn't ask.

**The notice of a new phrase.** When the group gets a new recovery phrase, every other device
says so, once, in a dialog over the window in use: **"A recovery phrase was made"**, "It was made
on ‹Pixel 9› on 24 December. Anyone who has its 24 words can read what you sync. If it wasn't
you, remove it.", with *It was me* and *Remove the phrase*.
- It comes at the device's next sync, in the browser only, never as a system notification: a
  browser that isn't running doesn't sync, so it has nothing to tell until it is opened and has
  synced once. It waits for a regular window, for the first-run questions, and for a locked browser
  to be unlocked.
- *It was me* closes it for good on this device. Each device asks for itself, so an answer given on
  a stolen one silences no other. Escape, Back or closing the window is no answer: it comes back
  the next time the browser starts.
- *Remove the phrase* does what Settings → Sync's does, with no second question, then opens the
  *Devices* part of Settings → Sync, saying "The phrase is removed. If ‹Pixel 9› was lost or
  stolen, remove it here too.": a device still in the group could make another.
- It is about the phrase the group has now: one replaced or ended meanwhile takes its notice with
  it, one that is open too, and a newer one brings its own. "The phrase is removed" is said only
  when this removed it. A device that joins, or restores from the phrase, isn't told of the one
  already there, nor is one that updates to the first version with the notice.
- The phrase's card in Settings → Sync always says where and when it was made, on every device:
  "Made on ‹Pixel 9›, 24 December 2026" ("Made on this device, …"), or only the date when that
  device's name isn't known.

**The notice of a new device.** When a device comes into the group, every other device says so in
the same way, but for the one that let it in: **"‹Galaxy S30› was added to sync"**, "It was added on
‹Pixel 9› on 24 December, and gets everything you sync. If it wasn't you, remove it.", with *It was
me* and *Remove…*. For a device restored from the recovery phrase it says "It was added with your
recovery phrase on 24 December…": whoever did that has the words. When its record doesn't say how it
came, the notice is "It gets everything you sync. If it wasn't you, remove it."
- When it comes, *It was me*, and Escape or Back are as for the phrase's notice. With both to show,
  the phrase's comes first.
- *Remove…* asks what *Remove* in Settings → Sync asks, since that ends the recovery phrase too,
  then opens *Devices*, saying "‹Galaxy S30› is removed. If ‹Pixel 9› was lost or stolen, remove it
  here too." (for one restored from the phrase, only the first sentence: the phrase has ended).
  *Cancel* goes back to the notice.
- Several new at once share one notice: **"3 devices were added to sync"**, with each one's name,
  where and when, *It was me* for all of them, and *See devices*, which opens *Devices* and is no
  answer: the notice comes back for those still there.
- A device that is removed or leaves takes its notice with it, and one that left and joins again is
  new again. A device that joins or restores isn't told of those already there, nor is one that
  updates to the first version with the notice.
- *Devices* in Settings → Sync says under each device where and when it was added ("Added on ‹Pixel
  9›, 24 December 2026", "Added with the recovery phrase, …"), where its record says, this device
  among them.

**Locking the browser.** Settings → Privacy and security has **Lock Little Browser**, for the whole
browser, every profile and incognito included, and for this device only: it doesn't sync. Its
choices: *Don't lock* (the default), or lock when Little Browser starts and after some time away:
*Right away* (phones and tablets only), *After 1 minute*, *After 5 minutes*, *After 15 minutes*,
*After 1 hour*, and on a Mac also *Only when it starts*. Its line says "Asks for your fingerprint,
face or phone lock" ("Touch ID or your Mac's password"), or, with no password or screen lock on
the device, "Set a screen lock on this phone first" ("Set a password for your Mac first"), the
choices faded.
- **Any change to it asks for the unlock**, turning it on too, so nobody is locked out by a prompt
  that doesn't work here, and nobody holding an unlocked browser can turn it off.
- **Asked once**, as every setting the user should choose is (section 12): after auto-PiP's question
  and before the password manager's, once per browser, on a new install and on the first window
  after the update: "Lock Little Browser when you're away?", with *Don't lock* chosen, *Lock after 5
  minutes away* and only *Use this*. It says that a locked browser shows nothing until it is
  unlocked, that it locks each time it starts too, and where to change this. Choosing the lock asks
  for the unlock; cancelled, the question stays. A device with no password or screen lock isn't
  asked until it has one.
- **Away**, on a phone or tablet, is from when no part of Little Browser is on screen: another app,
  the home screen, the screen off. The app shrunk into picture-in-picture is still on screen. On a
  Mac it is from the last key or pointer input in any app: a browser window is often read beside
  another app, and one in use elsewhere on the Mac isn't left alone. A video playing in Little
  Browser that keeps the display on counts as use until it ends, and so does unlocking the browser.
  The Mac's own lock screen or sleep doesn't start the time again, and what is typed on that lock
  screen doesn't count as use.
- **Starting** always locks, after an update's or a crash's restart too, and on a phone also when
  the system had ended the app meanwhile, however short the time away. A window that opens while the
  browser is locked is locked.
- **While locked**, every window shows only the lock screen: the logo, "Little Browser is locked"
  and *Unlock*. Nothing else of the browser is in sight or in reach: no page, tab, title or address,
  in its windows, little windows, Peeks, dialogs, DevTools, installed sites, and on Android its
  Custom Tabs, Settings, history, bookmarks and downloads screens and the search widget's. On a Mac
  the window titles and the Dock menu name no page, the menus of pages (History, Bookmarks, Tab,
  Spaces) are gone, and only Quit, Hide, Minimise, closing a window and going to the next one work;
  File › Share, the Touch Bar, Handoff, AppleScript and extensions' shortcuts give away nothing and
  do nothing. On Android the assistant and Handoff get no page.
- **Outside the app, while the lock is on**, before it is locked too: Android's Recents shows no
  picture of the app and doesn't name a Custom Tab's page, and the bookmarks widget says "Bookmarks
  are hidden while Little Browser's lock is on". Android 11 and 12 can leave out Recents' picture
  only for windows that no screenshot can show either, so there screenshots of Little Browser don't
  work while the lock is on. Android 13 and later allow them until it locks.
- **Unlocking**: the system's prompt opens by itself as the browser comes to the front, once; closed
  without unlocking, *Unlock*, Return or Space open it again. One unlock is for every window, and
  everything is as it was left, a half-filled form too.
- **What goes on meanwhile**: downloads, sync, sound and a video already popped out, which goes back
  to its tab only after the unlock. None pops out because the browser locks. The system's media
  controls work, but don't name what plays; on Android, what is paused they don't name from when
  Little Browser leaves the screen, if the lock is on. Sites' notifications still show, as the system's
  settings have them; a tap on one, or on a finished download's, asks for the unlock first. So does
  a link from another app, a file or a page shared to Little Browser: it opens once unlocked, and is
  dropped if the browser quits before. Pages sent from another device wait with their notice.
- **Incognito's own lock** on Android (*Lock incognito tabs when you leave Little Browser*,
  Chromium's) stays a setting of its own. An unlock of the browser counts for it, so there are never
  two prompts in a row.
- **If the device's lock goes**, the browser opens without asking, and the setting's line says a
  screen lock is needed; it locks again once there is one. Taking a device's lock off needs that
  lock, so this gives nobody a way in.
- Android 10 and Linux have neither the unlock nor the lock (design.md §7.14): a phrase is made and
  a device added without it, and the setting isn't shown.

---

## Not built yet

Specified, so the intent isn't lost, but not in the browser on any platform yet:

- **Group suggestions and auto-grouping** (section 6.1), today tabs only: when 3 tabs share a
  project or site, a subtle group button on hover and a command-bar offer ("Group 3 tabs from …")
  group them in place with a suggested name; the 3rd new tab in a row from the same project or
  site groups the three by itself (on by default, phones too); a setting, off by default, also
  gathers matching tabs opened at different times. "The same project or site" is host plus
  project path on hosts that hold many projects (GitHub, GitLab and self-hosted GitLab, Bitbucket,
  Codeberg, Atlassian, Google Docs, Notion, Figma), a host the user adds from a tab's menu
  (*Group by Project on ‹host›*), and otherwise the registrable domain. Tabs taken out of a group
  are never grouped by these rules again.
- **Drag a tab onto the middle of another** to make a group of the two (or join its group).
- **Shortcuts**: ⌥⌘G to group the selected tabs (⌘G stays Find next), Cmd+D to pin or unpin
  (Chromium's Bookmark This Tab has it now), Cmd+S to hide or show the sidebar (Chromium's Save
  Page has it now).
- **Sleep**: tabs left alone go to sleep after a while, dimmed, waking on click; a collapsed
  group's tabs sooner (a third of the time, at least 1 minute).
- **The footer's Downloads button**, on its left.
- **Incognito's own look on desktop**: a dark tint and an "Incognito" label in the sidebar.
- **Tabs on top** (section 3): the space controls in the tab row (the space's name and menu, its
  spaces' icons) and a sideways swipe there to switch space.
- **On desktop, as Android has it**: a space's *Profile ▸* to move it to another profile,
  reloading it in that profile's cookie jar.
- **Space switch**: the page cross-fading to the space's last active tab.
- **Command bar**: a 120 ms fade and scale as it opens; search
  suggestions from the engine, only if the user turns them on. On phones, the search screen's
  commands.
- **Peek**: Option+click as a setting instead of Shift+click, and links that leave the site of a
  pinned tab always opening in Peek (phones too).
- **Sync, the rest** (section 15, design.md §8):
  - *Turning it on* asks where devices meet, neither preselected: Little Browser's servers or
    your own storage (iCloud
    Drive, Google Drive, Dropbox, OneDrive, WebDAV or any synced folder; "We hold nothing.
    Changes can take a few minutes to arrive."), then offers the recovery phrase as it does now.
  - *Pairing with own storage*: through the folder, with *Pair through Little Browser's
    servers instead* explained (two encrypted messages of up to 4 KB, deleted when pairing
    finishes and unreadable after 10 minutes in any case; our servers see the two devices'
    addresses, none of your data).
  - *Settings → Sync*: *Change where devices meet*.
- **iOS** (iPhone and iPad): the whole app. On iPhone, holding a link shows the system link
  preview (UIContextMenu via `WKUIDelegate`) with our actions (Open in New Tab, also a tap on the
  preview; Open in Background; Copy Link; Share); iPad uses the desktop sidebar layout at
  ~700 pt and wider, its tabs a list only as there (section 2), and iPhone's home has the cards
  (section 10); there is no little window on iOS.
