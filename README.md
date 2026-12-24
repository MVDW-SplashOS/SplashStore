# Store

The app store of SplashOS, written in Rust with GTK 4 and libadwaita: the front page of Apple's App Store in a window that follows GNOME's design.

- **Discover**: the app of the day, illustrated stories about a few apps that belong together, videos, a numbered chart, and what is trending, new, and made for SplashOS, with a picture of what each looks like.
- **Search**: just start typing. Names, keywords and what an app does; the most popular of the good matches first.
- **An app**: videos and screenshots, what it is, what is new, ratings and reviews, its size and age rating, its add-ons, and in plain words what it may do on your computer.
- **Terminal**: compilers and other tools without a window. The page says what to type, and Open starts them in a terminal.
- **Installed** and **Updates**: open, uninstall (its data to the trash if you want), remove what no app needs any more, and see what is new before you update.
- **Offload**: an app goes to save space, its icon and data stay. A press on the icon downloads it again, add-ons included. In the Uninstall dialog, and in the menu of an app in the launcher.
- An app that is being installed is in the launcher at once, grey, with a bar that shows how far it is.
- Updates by itself, in the background and not on a metered connection. That, and whether apps are for everyone or only for you, is in Settings, under Apps.
- Opens `appstream:` links, `.flatpakref` and `.flatpak` files. What does not come from the Store is only installed after you agreed.

## Where the apps come from

From the sources flatpak has. On SplashOS that is <https://usrpkg.splashos.com>: everything on Flathub, some of it changed for SplashOS, and packages that are only there. The Store says which are which. [UserPackages](https://github.com/MVDW-SplashOS/UserPackages) makes that repository, and the front page with it. With other sources, Flathub's for example, the Store works too.

Reviews are from [ODRS](https://odrs.gnome.org), which GNOME and KDE use as well. They can be read here, not written. The Store sends the service the app and your language, and nothing that says who you are.

## Videos

They come from `videos.yml` in UserPackages, and from what apps bring themselves (`<video>` in AppStream). Only the picture is fetched until you press play. Then libmpv plays the file, or what yt-dlp finds on YouTube: a small version within seconds, which goes over into a sharp one. A page with a video of YouTube asks YouTube for its picture.

## Icons of apps that are not here

`src/place.rs` writes desktop files to `$XDG_RUNTIME_DIR/splash-store/installing` and `~/.local/share/splash-store/offloaded`. SplashShell adds both after all other data folders, so the app's own desktop file wins once it is there. How far an app is goes over the session bus: the signal `com.splashos.Store.Installing.Progress (sd)`, below 0 while it waits, 2 when it is over. The shell asks with `splash-store --restore ID`, `--offload ID`, `--stop ID` and `--uninstall ID`; the first three open no window.

## Building

    cargo build --release

Needs GTK 4.12, libadwaita 1.5, libflatpak 1.12 and libmpv, and `curl` and `yt-dlp` to run. `packaging/` is the recipe for SplashBuilder; every push to `main` publishes the package.

`splash-store --updates` does the background updates once. `--storage` prints what the apps and their data take, as JSON, and `--clean` removes what no app needs any more; Settings › Storage uses both (`src/storage.rs`).

## Tests

`cargo test`. The window test makes a flatpak repository of tiny apps (it needs `flatpak`, `ostree` and `ffmpeg`) and really installs, updates and removes them, in a folder of its own and without the network:

    env -u WAYLAND_DISPLAY -u DISPLAY GDK_BACKEND=x11 GTK_A11Y=none GSETTINGS_BACKEND=memory \
      dbus-run-session --config-file=tests/bus.conf -- xvfb-run -a cargo test --test gui

`--test shell`, started the same way, runs the program as the menu of an icon in the shell does (`--offload`, `--restore`): without a window, with failures as notifications.

`SPLASH_SHOTS=folder` leaves pictures of every page there.

The pages are in [SplashKit](https://github.com/MVDW-SplashOS/SplashKit) (`splash-store`), because the website shows them too; the catalogue is read there as well. `src/flatpak.rs` does the work, `src/shop.rs` is what all pages look at.
