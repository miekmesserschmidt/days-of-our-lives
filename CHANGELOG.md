# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[semantic versioning](https://semver.org/).

## [Unreleased]

## [0.9.1] - 2026-12-22

### Added

- **today**: `graph_smoothing` per weather graph (`[weather.temperature]`,
  `[weather.rain]`, `[weather.cloud_cover]`): a whole number from 0 (none, the
  default) to 100 (the most).

## [0.9.0] - 2026-12-22

### Added

- The bar reloads its configuration when `config.toml` or a `plugins.d/*.toml`
  changes (in the global or the user dir). Plugin instances whose settings changed
  are restarted in place; the others keep running. A bar whose own settings or set
  of instances changed is rebuilt. An invalid file is logged and the running
  configuration kept.

- **Location profiles** in a new `locations.toml` (global and user dir, merged like
  `config.toml`, reloaded on change): named profiles with `name`, `place`
  (geocoded), `latitude`/`longitude` and `timezone`, all optional. The clock,
  day-display, today and weather instances pick one with `location_profile`; without
  one they get a blank profile. What a profile leaves out is the public IP address's
  location and time zone (ipwho.is, looked up in the background and retried every 10
  minutes), else the system's time zone and its coordinates. The bar sends the
  profile to the plugin in `init` (`location`); `check-config` shows it.
- Plugin SDK: a `place` feature that resolves a profile: `place::zone()`,
  `place::watch_zone()`, `place::coordinates()`, `place::check()`, plus
  `place::ip_place()`, `place::geocode()`, `place::system_location()` and
  `place::Zone`. The Python SDK puts the profile in `frame["location"]`.

### Changed

- **Breaking:** location and time zone keys moved from the plugins into location
  profiles. Removed: `timezone` (clock, day-display), `weather.latitude` /
  `weather.longitude` (today), and `location`, `latitude`, `longitude` and `name`
  (weather). Old configs fail with an error naming the key; put the values in a
  profile in `locations.toml` and select it with `location_profile`.

## [0.8.1] - 2026-12-12

### Changed

- **today**: without `latitude`/`longitude` the weather is for the location of the
  public IP address (looked up at ipwho.is, retried on every refresh until it
  succeeds), falling back to the system's time zone. The lookup runs in the
  background, so start-up no longer waits for it; cached forecasts still show at once.

## [0.8.0] - 2026-12-12

### Added

- **today**: weather graphs over the events (`[weather]`, off by default): the hourly
  temperature, rain (mm or inch per hour) and cloud cover (%) from Open-Meteo, 7 days
  back to 7 days ahead. The place is `latitude`/`longitude`, or by default the
  system's (the coordinates of its time zone). Per graph (`[weather.temperature]`,
  `[weather.rain]`, `[weather.cloud_cover]`): `show`, `unit`, `color`, `opacity`,
  `z_index`, `width` and the `min`/`max` of its scale. Rain and cloud cover are filled
  below their line; the temperature line is coloured by temperature, from blue when
  cold to maroon at 40 °C and above. `zero_horizontal` (top | bottom) and
  `zero_vertical` (left | right) put the graphs' zero on either side. Hovering the
  timeline puts a dot on every graph and adds the weather at that moment to the
  tooltip. Forecasts are cached for offline starts.
- **today**: per feed `opacity` (the events' fill, default 0.85) and `z_index`
  (default 0), which stacks the feeds' events among each other and among the weather
  graphs (higher = on top).
- [examples/multi-day](examples/multi-day) shows the weather graphs.

## [0.7.0] - 2026-12-12

### Fixed

- Hyprland clients that are not on a workspace yet (e.g. while mapping) no longer
  fail to parse; their workspace `id` defaults to 0.

## [0.6.0] - 2026-12-05

### Added

- **resources** plugin: a graph of the last `minutes` (default 5) of CPU use (the
  average over all cores), memory use, network traffic and the battery level, one
  line each, in `cpu_color`, `ram_color`, `network_color` and `battery_color`;
  `show_cpu`, `show_ram`, `show_network` and `show_battery` switch lines off. The
  network line counts the physical interfaces (or `network_interfaces`) and scales
  itself to the busiest moment shown (or to `network_scale_kb`). Hover for the current values. With
  `panic_on_battery_low` (default `true`), the slot flashes in `panic_color` and shows
  the battery percentage while the battery is below `battery_low_threshold` % (default
  15) and discharging.
- [examples/multi-day](examples/multi-day) shows the resources graph on both bars.

## [0.5.0] - 2026-12-05

### Added

- **weather** plugin: the weather at a place from Open-Meteo (free, no API key). The
  place is a city or suburb name (`"Hatfield, England"` to narrow it down) or
  `latitude`/`longitude`. Drawn from an SVG template like day-display's, with tags
  such as `{icon}`, `{temp}`, `{min}`, `{max}`, `{unit}`, `{summary}`, `{chance}`,
  `{uv}`; the built-in template shows the icon, the current temperature and today's
  min–max. Hover for a short report ("high uv, cloudy with 60% chance of
  thundershowers late afternoon"). Fetches every 15 minutes (`refresh_minutes`),
  Celsius by default (`temperature_unit`), cached for offline starts. Icons:
  Meteocons (MIT), in colour or monochrome.
- [examples/multi-day](examples/multi-day) shows the weather on both bars.

## [0.4.0] - 2026-12-05

### Added

- **day-display** plugin: the current date (and time) from an SVG template. Tags such
  as `{daynum}`, `{day}`, `{shortday}`, `{month}`, `{shortmonth}`, `{year}`, `{week}`,
  `{hour}`, `{minute}`, `{second}`, `{millisecond}`, with formats like `{month:upper}`
  and `{daynum:02}`. Built-in template: a one-day calendar page; `template` points at
  your own SVG; `--default-template` prints the built-in one. Redraws only as often
  as the template needs.
- Example [examples/multi-day](examples/multi-day) shows day-display with the built-in
  page and a custom template.

### Changed

- The **calendar** plugin is now called **today**: `plugin = "today"`, executable
  `dool-plugin-today`, cache in `~/.cache/days-of-our-lives/today/`. Its options are
  unchanged (feeds are still `[[calendars]]`).
- **today**: the date header has no calendar icon any more; it shows the day as one
  lowercase line (`sat 5`), on vertical bars too.

## [0.3.0] - 2026-11-29

### Added

- `run.sh`: build the bar and plugins from the checkout and run the bar against a
  config dir (default `examples/left-clock`), next to any bar already running.
- `--no-lock`: start the bar even if one is already running on the display.
- **calendar**: `reverse_scroll` (default `false`) swaps the scroll directions
  (up = next day), e.g. to match a touchpad with natural scrolling.

## [0.2.0] - 2026-11-29

### Added

- **calendar**: scroll over the calendar to browse days — down for the next day, up
  for the previous one.
- **calendar**: `return_to_current_day` (default `true`) and
  `return_to_current_day_timeout_s` (default `10`; `0` = at once): after browsing,
  return to today once the pointer has left the slot for that long. Moving the
  pointer back in cancels the return.
- **calendar**: `show_date` (default `true`): a date header per day with a calendar
  icon, the short day name and the day of the month (`Sun 29`). Today's header is
  lightly highlighted (`today_highlight`, default `""` = the text colour at 15 %).
  Hovering the header shows the full date.
- **calendar**: `display_days_backward` and `display_days_forward` (both default `0`):
  also show that many days before / after the current day, as rows on a horizontal
  bar and columns on a vertical one. Their timelines line up, so an hour is at the
  same place in every day. At most 31 days in all.
- Example [examples/multi-day](examples/multi-day): yesterday, today and tomorrow on a
  top bar (rows) and a right bar (columns).

### Changed

- **calendar**: past days are fully shaded, future days not at all; the now line is
  only drawn on today.
- **calendar**: at midnight the calendar moves on to the new day only if it was
  showing today, so a day being browsed stays put.
- **calendar**: event ids (`ev-<n>`) count through the events of all shown days.

## [0.1.0] - 2026-11-22

Initial version.

### Added

- The bar: GTK4 + gtk4-layer-shell, any number of bars on any display and screen edge
  (left/right bars are vertical), margins and reserved space; one bar process per
  Wayland display.
- Plugins are programs (`dool-plugin-<name>` on `$PATH`) speaking newline-delimited
  JSON over stdin/stdout: they draw SVG and receive mouse events. Rust SDK
  (`dool-plugin-sdk`) and a Python helper (`plugin-sdk-python`).
- Configuration: TOML in `/etc/days-of-our-lives/` deep-merged with
  `~/.config/days-of-our-lives/`, one `plugins.d/*.toml` per plugin instance, GTK CSS
  styling that reloads live. `check-config`, `plugins list` and `plugins init`
  commands.
- Plugins: `clock` (analogue clock, custom SVG faces), `calendar` (today's events from
  ICS feeds on a 24 h timeline with a progress shade, now line and hover tooltips),
  `workspaces` (Hyprland workspace grid), `windows` (an icon per window).
- Nix flake with a NixOS module, and a systemd user service.
- Examples: [examples/etc/days-of-our-lives](examples/etc/days-of-our-lives) and
  [examples/left-clock](examples/left-clock).

[Unreleased]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.9.1...HEAD
[0.9.1]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.8.1...v0.9.0
[0.8.1]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/miekmesserschmidt/days-of-our-lives/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/miekmesserschmidt/days-of-our-lives/releases/tag/v0.1.0
