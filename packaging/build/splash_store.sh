# splash-store - SplashOS Store. Needs gtk4, splash_adwaita, flatpak
# (libflatpak). Crates are vendored in the release tarball: offline build.
# Runtime tools: curl (the front page, reviews, screenshots).
export CARGO_HOME="$PWD/.cargo-home"
cargo build --release --offline

install -v -D -m755 target/release/splash-store /usr/bin/splash-store
install -v -D -m644 data/com.splashos.Store.desktop /usr/share/applications/com.splashos.Store.desktop
install -v -D -m644 data/com.splashos.Store.svg /usr/share/icons/hicolor/scalable/apps/com.splashos.Store.svg
install -v -D -m644 data/settings/com.splashos.Store.json /usr/share/splashos/settings/com.splashos.Store.json

# updates in the background, for every user
install -v -D -m644 data/splash-store-updates.service /usr/lib/systemd/user/splash-store-updates.service
install -v -D -m644 data/splash-store-updates.timer /usr/lib/systemd/user/splash-store-updates.timer
install -v -d /usr/lib/systemd/user/timers.target.wants
ln -svf ../splash-store-updates.timer /usr/lib/systemd/user/timers.target.wants/

# an older cache would hide the icon
gtk4-update-icon-cache -qtf /usr/share/icons/hicolor
