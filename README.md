# days-of-our-lives


A simple, plugin based desktop bar for [Hyprland](https://hypr.land), written in Rust
with GTK4 and gtk4-layer-shell. 
This is a vibe-coded hyperland bar with some plugin functionality that I want. It may not be of any use to you.

- **Plugins are programs.** Anything named `dool-plugin-<name>` on your `$PATH` is a
  plugin. It draws an SVG picture and gets mouse events as JSON over stdin/stdout —
  write one in any language.
- **Bars anywhere.** Any number of bars, on any display and any screen edge (left and
  right bars are vertical), with margins and reserved space.
- **TOML for structure, CSS for looks.** Global settings in `/etc/days-of-our-lives/`,
  overridden by `~/.config/days-of-our-lives/`. Styling is real GTK CSS; config and CSS reload live.

Included plugins:

| Plugin | What it shows |
|--------|---------------|
| `clock` (Python) | an analogue clock, rendered by [py-analogue-clock](https://github.com/miekmesserschmidt/py-analogue-clock); your own SVG faces work |
| `today` | today's events from ICS feeds (one colour per feed) on a 24 h timeline, with a progress shade and a "now" line; hover an event for its name; optionally several days (rows on a horizontal bar, columns on a vertical one); scroll for the next / previous day; a date header ("sun 29"); optional weather graphs (temperature, rain, cloud cover) over the events; horizontal or vertical |
| `workspaces` | a grid of Hyprland workspaces with their windows as tiny rectangles; click to switch |
| `windows` | an icon per window on the active workspace; click to focus |
| `day-display` | the current date (and time) from an SVG template with `{tags}` like `{daynum}`, `{month}`, `{hour}`; by default a one-day calendar page; point `template` at your own SVG |
| `weather` | the weather at a place (name or coordinates) from [Open-Meteo](https://open-meteo.com): an icon, the current temperature and today's min–max from an SVG template; hover for a short report ("high uv, cloudy with 60% chance of thundershowers late afternoon") |
| `resources` | a graph of the last few minutes of CPU, memory, network and battery, one coloured line each; flashes when the battery runs low |

The full design is in [design/plan.md](design/plan.md).

## Install (Nix)

```bash
nix run github:miekmesserschmidt/days-of-our-lives          # try it
nix profile install github:miekmesserschmidt/days-of-our-lives
```

On NixOS, use the module (it writes the global config to `/etc` and starts the bar as a
systemd user service):

```nix
{
  inputs.days-of-our-lives.url = "github:miekmesserschmidt/days-of-our-lives";
  # in your configuration:
  imports = [ inputs.days-of-our-lives.nixosModules.default ];
  programs.days-of-our-lives = {
    enable = true;
    settings.bars.main = { output = "*"; edge = "top"; };
    plugins = {
      clock = { plugin = "clock"; position = { section = "start"; }; };
      workspaces = { plugin = "workspaces"; position = { section = "end"; }; };
    };
    style = ''
      .bar { background-color: rgba(30, 30, 46, 0.8); }
    '';
  };
}
```

## Start

- systemd (restarts on crash): `systemctl --user enable --now days-of-our-lives`
  (the unit is in `share/systemd/user/`). Without UWSM, import Hyprland's environment
  first: `exec-once = dbus-update-activation-environment --systemd --all`.
- or in your Hyprland config: `exec-once = days-of-our-lives`

Only one bar process runs per Wayland display, so doing both is harmless
(`--no-lock` lifts this, for development).

## Configure

```text
/etc/days-of-our-lives/config.toml        ~/.config/days-of-our-lives/config.toml
/etc/days-of-our-lives/style.css          ~/.config/days-of-our-lives/style.css
/etc/days-of-our-lives/plugins.d/*.toml   ~/.config/days-of-our-lives/plugins.d/*.toml
```

User files are deep-merged over the global ones (tables key by key; other values are
replaced). A user `plugins.d/clock.toml` overrides the global `clock.toml`;
`enabled = false` switches a global bar or plugin instance off. `--config-dir <dir>`
uses another user dir; `$DOOL_ETC_DIR` replaces `/etc/days-of-our-lives`. The TOML
files are watched: when a `plugins.d/*.toml` changes, the instances whose settings
changed are restarted with the new settings (the others keep running); a bar whose own
settings or set of instances changed is rebuilt. An invalid file is logged and the
running configuration kept. `log_level` still needs a restart. CSS reloads live too.

### Bars — `config.toml`

```toml
plugin_path = []          # extra dirs searched for dool-plugin-* before $PATH
log_level = "info"        # error | warn | info | debug

[bar_defaults]            # shared by all bars; any bar key can go here
margin = 0                # 6 | [vertical, horizontal] | [top, right, bottom, left]
gap = 0                   # extra space kept free between bar and windows

[bars.main]
output = "*"              # connector name (hyprctl monitors), "*" = every display
edge = "top"              # top | bottom | left | right

[bars.side]
output = "DP-1"
edge = "left"
margin = [8, 0, 8, 8]
```

| Key | Default | Meaning |
|-----|---------|---------|
| `output` | `""` | connector name (`hyprctl monitors`); `"*"` = a copy on every display; `""` = the compositor's choice |
| `edge` | `"top"` | `top` \| `bottom` \| `left` \| `right`; left and right bars are vertical |
| `layer` | `"top"` | `background` \| `bottom` \| `top` \| `overlay` |
| `exclusive` | `true` | reserve screen space so windows don't overlap the bar |
| `margin` | `0` | px from the screen edges |
| `gap` | `0` | extra px kept free between the bar and windows |
| `enabled` | `true` | `false` switches the bar off (e.g. a global one) |

Without any `[bars.*]`, there is one bar called `main` built from `[bar_defaults]`.
The bar's thickness is set in CSS (see [Styling](#styling)).

### Plugin instances — `plugins.d/*.toml`

Each file is one plugin instance, named after the file (`clock.toml` → instance
`clock`, CSS `#clock`). The same plugin can run several times under different names.
Besides the plugin's own keys, every file has:

```toml
plugin = "today"       # required: runs dool-plugin-today
enabled = true            # false switches the instance off
location_profile = "home" # a profile from locations.toml (default: none = a blank one)

[position]
bar = ["main", "side"]    # one bar or several (default "main")
section = "center"        # start | center | end (default start)
order = 0                 # sort key within the section (lower first)
expand = false            # true: take the remaining space along the bar
```

Relative paths in a plugin's config are relative to its TOML file; `~/` is `$HOME`.

### Locations — `locations.toml`

Where and in which time zone the clock, day-display, today and weather plugins work
comes from named location profiles in `locations.toml` (global and user dir, merged
like `config.toml`). An instance picks one with `location_profile = "<name>"`.

```toml
[home]
name = "Linden"                    # what to call it, e.g. {place} in the weather plugin
place = "Pretoria"                 # a place name, geocoded with Open-Meteo …
# latitude = -26.1365              # … or coordinates instead (not both)
# longitude = 27.9915
timezone = "Africa/Johannesburg"   # IANA zone

[travel]                           # a blank profile: everything from the IP address
```

Every key is optional. What a profile leaves out (and everything, for an instance
without `location_profile`) is filled in, in order, from:

1. the public IP address: its location and time zone, from
   [ipwho.is](https://ipwho.is) (looked up in the background and retried every 10
   minutes until it succeeds; until then the system's is used);
2. the system: its time zone (`$TZ`, `/etc/localtime`, `/etc/timezone` or
   `timedatectl`), and that zone's coordinates in the tz database's `zone1970.tab`.

Set `timezone` and `latitude`/`longitude` (or `place`) to keep the plugins off the
network for this. `days-of-our-lives check-config` shows each instance's profile.

### Commands

```bash
days-of-our-lives                        # run the bar (same as `run`)
days-of-our-lives check-config           # validate everything, show missing plugins
days-of-our-lives plugins list           # installed plugins and which instances use them
days-of-our-lives plugins init today [instance]      # write a plugin's documented
                                                     # default config to plugins.d/
days-of-our-lives --config-dir DIR --log-level debug
days-of-our-lives --no-lock              # run even if a bar is already running
dool-plugin-<name> --default-config      # a plugin's documented default config
```

### Examples

- [examples/etc/days-of-our-lives](examples/etc/days-of-our-lives) — a global config
  with a top bar.
- [examples/left-clock](examples/left-clock) — a 48 px wide bar on the left: clock
  (custom face `plugins.d/clock.svg`), vertical calendar, 4×4 workspace grid and window
  icons. Try it with `days-of-our-lives --config-dir examples/left-clock`.
- [examples/multi-day](examples/multi-day) — the calendar showing yesterday, today
  and tomorrow on a top bar (as rows) and a right bar (as columns); scroll through the
  days, it returns to today after 5 s. Also `day-display` twice: the built-in calendar
  page and a custom template with the date and a ticking time; the `weather`; and a
  `resources` graph.

## Plugins

Every option below is optional except where noted; the values shown are the defaults.
Colours are `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` or CSS names; `""` usually means
"the slot's CSS text colour".

### clock

An analogue clock, rendered by
[py-analogue-clock](https://github.com/miekmesserschmidt/py-analogue-clock). Hover for
the date.

```toml
plugin = "clock"
location_profile = "home"          # the time zone (see Locations)
face = ""                          # "" = the bundled face, or the path of your own SVG
update_interval_seconds = "auto"   # "auto" = 1 with a second hand, else 60; or seconds
tooltip_format = "%A, %d %B %Y"    # strftime; "" = no tooltip
```

A custom face is any SVG with elements `id="hour-hand"`, `id="minute-hand"` and
optionally `id="second-hand"`, drawn pointing at 12. They turn around the centre of the
SVG, or around an element `id="transform-center"` (per hand:
`transform-center-hour`, `-minute`, `-second`). See
[examples/left-clock/plugins.d/clock.svg](examples/left-clock/plugins.d/clock.svg).

### today

Events from ICS feeds on a 24 h timeline, one colour per feed, with the elapsed part of
the day shaded and a "now" line. Overlapping events share the width in lanes; all-day
events are a thin strip.

- **Hover** an event for its name, time, calendar and location; hover a date header for
  the full date.
- **Scroll** down / up for the next / previous day (`reverse_scroll` swaps this, e.g.
  for touchpads with natural scrolling). Past days are fully shaded, future days not at
  all; the now line is only on today.
- After the pointer leaves, it **returns to today** (`return_to_current_day`).
- **Several days:** `display_days_backward` / `display_days_forward` add days before /
  after the current one — rows on a horizontal bar, columns on a vertical one, with
  aligned timelines.
- **Weather** (`[weather]`, off by default): graphs of the hourly temperature, rain
  and cloud cover from [Open-Meteo](https://open-meteo.com), drawn over the events,
  for 7 days back and 7 days ahead. **Hover** the timeline for a dot on every graph
  and the weather at that moment in the tooltip ("sat 12 14:30 · 27.3 °C · rain
  0.4 mm/h · cloud 60%"; below the event's details when over an event).

```toml
plugin = "today"
location_profile = "home"          # time zone and weather place (see Locations)
orientation = "auto"               # horizontal | vertical | auto (= follow the bar)
refresh_seconds = 120              # reload every feed this often (minimum 10)
show_all_day = true                # thin strip for all-day events
hour_labels = true                 # hour ticks with labels (if there is room)
now_line_color = "#ff5555"
now_line_width = 2
past_shade = "#00000066"           # overlay on the elapsed part of the day
text_color = ""                    # labels; "" = CSS text colour
event_text_color = "#11111b"       # titles on the events
tooltip = true                     # hover tooltips
tooltip_details = true             # add time, calendar name and location
hover_outline = ""                 # outline of the hovered event; "" = text colour
show_date = true                   # header per day: "sun 29" on one line
today_highlight = ""               # header background on today; "" = light text colour
return_to_current_day = true       # back to today after the pointer leaves …
return_to_current_day_timeout_s = 10   # … this many seconds later (0 = at once)
reverse_scroll = false             # true: scroll up = next day
display_days_backward = 0          # extra days before the current one
display_days_forward = 0           # extra days after it (at most 31 days in all)

[[calendars]]                      # one table per feed (any number)
name = "work"                      # shown in tooltips
color = "#89b4fa"                  # required
show_text = true                   # false: blocks only (hover still shows the name)
opacity = 0.85                     # fill opacity of the events, 0..1
z_index = 0                        # stacking with the other feeds and the weather
                                   # graphs (1..3 by default): higher = on top
# exactly one of:
url = "https://example.com/work.ics"           # https://, webcal:// or file://
# url_file = "~/.config/days-of-our-lives/secrets/work-ics-url"   # a file holding a secret URL
# path = "work.ics"                            # a local file

[weather]                          # weather graphs over the events
enabled = false
refresh_minutes = 30               # fetch the forecast this often (at least 5)
zero_horizontal = "bottom"         # the graphs' zero side on a horizontal timeline: top | bottom
zero_vertical = "left"             # … and on a vertical one: left | right

[weather.temperature]              # a line, coloured by temperature
show = true
unit = "celsius"                   # celsius | fahrenheit
color = ""                         # "" = blue when cold … red, maroon at 40 °C and above
opacity = 1.0                      # 0..1
z_index = 3                        # higher = on top
width = 1.5                        # line width
graph_smoothing = 0                # 0 (none) .. 100 (the most), whole numbers
# min = 5                          # values at the zero side and the far side;
# max = 35                         # left out = the forecast's range

[weather.rain]                     # all precipitation per hour, filled below the line
show = true
unit = "mm"                        # mm | inch (per hour)
color = "#3b82f6"
opacity = 0.5
z_index = 2
width = 0                          # an outline on top of the area; 0 = none
graph_smoothing = 0
# min = 0
# max = 10                         # left out: 10 mm/h (0.4 inch/h)

[weather.cloud_cover]              # in %, filled below the line
show = true
unit = "percent"
color = "#9ca3af"
opacity = 0.35
z_index = 1
width = 0
graph_smoothing = 0
# min = 0
# max = 100
```

Feeds handle recurring events (`RRULE`, `RDATE`, `EXDATE`, moved or cancelled
instances), time zones and all-day events. Downloads are cached in
`~/.cache/days-of-our-lives/today/`, so events show at once and offline. Secret URLs
are never logged.

The timeline, the events and the weather hours are in the location profile's time
zone, the weather is for its place (see [Locations](#locations--locationstoml)).

Weather: the forecast is fetched with `past_days = 7` and `forecast_days = 8` (today
and 7 more), so the graphs are there while you scroll a week either way. Each graph spans its day band from `min` at the
zero side to `max` at the other (values beyond are clipped), drawn over the events and
under the past shade. `graph_smoothing` averages a graph over the time around each point (at 100
mostly the 2 hours either side), which rounds the corners and lowers short peaks; the tooltip
keeps the forecast's values. The temperature colours are fixed per °C (-10 dark blue, 0 blue, 10
light blue, 18 pale yellow, 25 orange, 32 red-orange, 36 red, 40 maroon). Forecasts
are cached in `~/.cache/days-of-our-lives/today/<instance>-weather.json`.

### workspaces

A `columns × rows` grid of Hyprland workspaces, each with its windows as small
rectangles at their real positions. **Click** a cell to switch to it, **scroll** to step
to the next / previous workspace, **hover** for its windows.

```toml
plugin = "workspaces"
columns = 3
rows = 2
this_output_only = true            # true: this display's workspaces (in id order);
                                   # false: workspaces first .. first+columns*rows-1
first = 1
show_windows = true
show_numbers = false
active_color = "#cba6f7"
workspace_color = "#313244"
window_color = ""                  # "" = CSS text colour
focused_window_color = "#f5c2e7"
hover_color = "#45475a"
tooltip = true
poll_seconds = 2                   # safety-net refresh; 0 = off
```

### windows

An icon per window on this display's active workspace. **Click** to focus it,
**middle-click** to close it (if enabled), **hover** for its title.

```toml
plugin = "windows"
columns = 4                        # at most columns*rows icons; then the last is "+N"
rows = 1
order = "position"                 # position (on screen) | focus (most recent first) | class
icon_theme = ""                    # "" = the default GTK icon theme
highlight_focused = true
highlight_color = ""               # "" = CSS text colour
hover_color = "#45475a"
tooltip = true
middle_click_closes = false
```

### day-display

The current date — and the time, if you like — drawn from an SVG template. Tags in
braces such as `{daynum}` or `{month}` are replaced by the current values. The built-in
template is a one-day calendar page (red header, binder rings, short month, day of
the month); point `template` at your own SVG for any other look.

```toml
plugin = "day-display"
location_profile = "home"          # the time zone (see Locations)
template = ""                      # "" = the built-in page, or the path of your SVG
tooltip = "{day} {daynum} {month} {year}"   # same tags; "" = no tooltip
interval_ms = 0                    # redraw interval; 0 = as often as the template needs

[position]
bar = "main"
section = "start"
```

**Tags** (example values for Sunday 29 November 2026, 14:05:09.042, UTC+2):

| Tag | Value | Example |
|-----|-------|---------|
| `{year}` | year | `2026` |
| `{shortyear}` | year, 2 digits | `26` |
| `{month}` | month name | `November` |
| `{shortmonth}` | short month name | `Nov` |
| `{monthnum}` | month number (1–12) | `11` |
| `{daynum}` | day of the month (1–31) | `29` |
| `{ordinal}` | English ordinal suffix of the day | `th` (`{daynum}{ordinal}` → `29th`) |
| `{day}` | weekday name | `Sunday` |
| `{shortday}` | short weekday name | `Sun` |
| `{weekday}` | weekday number, ISO (Monday = 1 … Sunday = 7) | `7` |
| `{yearday}` | day of the year (1–366) | `333` |
| `{week}` | ISO week number (1–53) | `48` |
| `{date}` | ISO date | `2026-11-29` |
| `{time}` | 24 h time | `14:05` |
| `{hour}` | hour, 24 h, 2 digits | `14` |
| `{hour12}` | hour, 12 h (1–12) | `2` |
| `{ampm}` | `AM` / `PM` | `PM` |
| `{minute}` | minute, 2 digits | `05` |
| `{second}` | second, 2 digits | `09` |
| `{millisecond}` | millisecond, 3 digits | `042` |
| `{utcoffset}` | offset from UTC | `+02:00` |
| `{color}` | the slot's CSS text colour | `#cdd6f4` |
| `{font}` | the slot's CSS font family | `sans-serif` |

**Formats** go after a colon:

| Format | For | Example | Result |
|--------|-----|---------|--------|
| `upper` | words | `{month:upper}` | `NOVEMBER` |
| `lower` | words | `{shortday:lower}` | `sun` |
| `0N` | numbers: zero-pad to N digits | `{daynum:02}/{monthnum:02}` | `06/03` on 6 March |
| `N` | numbers: pad with spaces to N | `{daynum:2}` | `␣6` on the 6th |

`{hour}`, `{minute}` and `{second}` are zero-padded to 2 and `{millisecond}` to 3 by
default; `{hour:1}` drops the padding (`9` instead of `09`). Names are English.

**Writing a template.** Start from the built-in one:

```bash
dool-plugin-day-display --default-template > ~/.config/days-of-our-lives/plugins.d/day.svg
```

then set `template = "day.svg"`. A template is any SVG; tags work in text and in
attributes, and their values are XML-escaped. For example:

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 40" width="120" height="40">
  <g font-family="{font}" fill="{color}" text-anchor="middle">
    <text x="60" y="15" font-size="13">{shortday} {daynum}{ordinal} {shortmonth:upper}</text>
    <text x="60" y="35" font-size="18" font-weight="600">{hour}:{minute}:{second}</text>
  </g>
</svg>
```

- Only known tags with a valid format are replaced; anything else in braces — CSS in a
  `<style>` element, `{month:02}` — stays as it is. Unknown `{words}` are logged as a
  warning (check the bar log for typos).
- The bar scales the template into the slot keeping its aspect ratio (from `viewBox`
  or `width`/`height`). Give the slot a matching size in CSS, e.g.
  `#day-display { min-width: 32px; }` on a horizontal bar or `min-height` on a vertical one.
- `{color}` and `{font}` make a template follow your theme; fixed colours work too.
- It redraws every minute, every second if the template uses `{second}`, and every
  100 ms with `{millisecond}` (or every `interval_ms`). Only changed pictures are sent
  to the bar, so a date-only template costs one redraw a day.
- Use several instances (e.g. `plugins.d/day-display.toml` and `plugins.d/day-text.toml`,
  both `plugin = "day-display"`) for several looks; see
  [examples/multi-day](examples/multi-day).

### weather

The weather at a place, from [Open-Meteo](https://open-meteo.com) (free, no API key),
drawn from an SVG template like day-display's. The built-in template shows the weather
icon, the current temperature and today's min–max. **Hover** for a short report:
"high uv, cloudy with 60% chance of thundershowers late afternoon" and the
temperatures.

```toml
plugin = "weather"
location_profile = "home"          # where (see Locations); none = the IP address's place
temperature_unit = "celsius"       # celsius | fahrenheit
wind_speed_unit = "kmh"            # kmh | ms | mph | kn
refresh_minutes = 15               # fetch the forecast this often (at least 1)
template = ""                      # "" = the built-in one, or the path of your SVG
icon_style = "fill"                # fill (in colour) | monochrome (in the CSS text colour)
tooltip = "{report}\n{temp}{unit} now, {min}–{max}{unit} today · {place}"   # "" = none

[position]
bar = "main"
section = "end"
```

- **Location:** from the location profile. Its `name` is shown as `{place}` (else the
  place found, the IP address's city or the coordinates). A `place` is looked up once
  with Open-Meteo's geocoding (by name only, so the first match wins). Add a region or country after a comma when the name
  is ambiguous: `"Hatfield, England"`, `"Springfield, Illinois"`, `"Paris, FR"`. If
  nothing matches, the log lists the places that were found. Small suburbs may be
  missing; use the nearest town or `latitude`/`longitude`.
- The forecast (and the place) is cached in `~/.cache/days-of-our-lives/weather/`, so
  it shows at once on start and offline. After a failed fetch it tries again within a
  minute.
- Before the first forecast arrives, numbers show as `–` and the icon as "N/A".

**Tags** (in the template and the tooltip; example values):

| Tag | Value | Example |
|-----|-------|---------|
| `{icon}` | the weather icon: an `<svg>` that fills the element it is in | see below |
| `{temp}` | current temperature, rounded | `28` |
| `{min}` / `{max}` | today's lowest / highest temperature | `17` / `31` |
| `{feels}` | apparent ("feels like") temperature | `26` |
| `{unit}` | `°C` or `°F` | `°C` |
| `{summary}` | the current conditions | `partly cloudy` |
| `{report}` | UV (moderate or worse), conditions, and the likeliest rain, snow or storm in the next 12 hours | `high uv, cloudy with 60% chance of thundershowers late afternoon` |
| `{chance}` | highest chance of precipitation in the next 12 hours, % | `60` |
| `{uv}` | highest UV index in the next 12 hours | `9` |
| `{humidity}` | relative humidity, % | `18` |
| `{wind}` / `{windunit}` | wind speed / its unit | `15` / `km/h` |
| `{place}` | the place name (or `name`) | `Pretoria` |
| `{updated}` | time of the forecast, local to the place | `17:15` |
| `{color}` / `{font}` | the slot's CSS text colour / font family | `#cdd6f4` |

Words take `upper` / `lower` (`{summary:upper}`). Times of day in the report are local
to the place: "early morning" (5–8 h), "late morning", "early afternoon", "late
afternoon" (15–17 h), "this evening", "tonight", "overnight" (0–4 h), "tomorrow …".

**Writing a template.** Start from the built-in one:

```bash
dool-plugin-weather --default-template > ~/.config/days-of-our-lives/plugins.d/weather.svg
```

then set `template = "weather.svg"`. Put `{icon}` inside an `<svg>` with the position
and size it should take; it keeps its square shape. For example, a wide one:

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 60" width="240" height="60">
  <svg x="0" y="0" width="60" height="60">{icon}</svg>
  <g font-family="{font}" fill="{color}">
    <text x="62" y="28" font-size="22" font-weight="600">{temp}{unit} {summary}</text>
    <text x="62" y="50" font-size="15" fill-opacity="0.7">{min}–{max}{unit} · {chance}% rain</text>
  </g>
</svg>
```

The template is redrawn when a new forecast arrives (or the bar's style changes). Size
the slot in CSS to match its aspect ratio, e.g. `#weather { min-width: 64px; }` on a
32 px high bar for the built-in 2 : 1 template.

Weather data by [Open-Meteo.com](https://open-meteo.com) (CC BY 4.0). Icons:
[Meteocons](https://github.com/basmilius/meteocons) by Bas Milius (MIT), in
`plugins/weather/icons/`.

### resources

A graph of the last few minutes: CPU use (the average over all cores), memory use,
network traffic and the battery level, each a line in its own colour, 0 % at the
bottom and 100 % at the top. New samples come in at the right. **Hover** for the
current values (network: down and up separately, and the current scale).

When the battery is below `battery_low_threshold` % and discharging, the slot
**flashes** in `panic_color` (twice a second) and shows the battery percentage, until
it is plugged in or charged above the threshold.

```toml
plugin = "resources"
minutes = 5                        # the graph shows the last … minutes
sample_seconds = 2                 # a point every … seconds (at least 0.5)
show_cpu = true
cpu_color = "#89b4fa"
show_ram = true
ram_color = "#a6e3a1"
show_network = true                # received + sent bytes per second
network_color = "#cba6f7"
network_interfaces = []            # [] = the physical ones; or e.g. ["wlan0", "eth0"]
network_scale_kb = 0               # top of the graph in kB/s; 0 = automatic
show_battery = true
battery_color = "#f9e2af"
line_width = 1.5
panic_on_battery_low = true        # flash while the battery is low and discharging
battery_low_threshold = 15         # % below which the battery counts as low
panic_color = "#f38ba8"
tooltip = true

[position]
bar = "main"
section = "end"
```

- CPU use comes from `/proc/stat`, memory from `/proc/meminfo` (caches count as free:
  used = 1 − `MemAvailable` / `MemTotal`), batteries from `/sys/class/power_supply`
  (the average of the system batteries; mouse or headset batteries are ignored).
  Without a battery there is no battery line and no flashing.
- Network traffic comes from `/proc/net/dev`, on the interfaces with a device behind
  them (`/sys/class/net/<name>/device`: Ethernet, Wi-Fi, USB modems), so `lo`,
  bridges, VPN tunnels and container links don't count the same traffic twice. Set
  `network_interfaces` to choose them yourself (the bar log lists the ones counted).
- The network line is scaled automatically: the top of the graph is the busiest
  moment shown, rounded up to 1, 2 or 5 × 10ⁿ bytes/s, at least 10 kB/s (so an idle
  connection stays near the bottom). It rescales as bursts scroll in and out; hover
  to see the scale. `network_scale_kb` fixes it instead (faster traffic is drawn at
  the top).
- `panic_on_battery_low` works with `show_battery = false` too.
- The graph starts empty and fills from the right; it is not kept across restarts.
- Give the slot a size in CSS, e.g. `#resources { min-width: 80px; }` on a horizontal
  bar or `min-height` on a vertical one.

## Styling

GTK4 CSS ([reference](https://docs.gtk.org/gtk4/css-properties.html)), from the global
and then the user `style.css`; edits apply live. Selectors:

```text
.bar#<bar>  .top .bottom .left .right  .horizontal .vertical  .output-<connector>
.section.start  .section.center  .section.end
.slot#<instance>  .plugin-<plugin>  .crashed  .missing  :hover
tooltip
```

```css
.bar { background-color: rgba(30, 30, 46, 0.6); border-radius: 10px; }
.bar.horizontal { min-height: 36px; }       /* thickness */
.bar.vertical   { min-width: 56px; }
#clock { min-width: 36px; }                 /* slot size along the bar */
.bar#side #today { min-height: 400px; }  /* per bar */
.slot:hover { background-color: rgba(255, 255, 255, 0.1); }
```

The bar's text colour and font are passed to plugins, so they follow your theme.
Plugins draw at the slot's size: set `min-width` (horizontal bars) or `min-height`
(vertical bars) per instance, or `expand = true` in `[position]` to fill the remaining
space.

## Writing a plugin

A plugin is an executable `dool-plugin-<name>` that:

1. answers `--describe` with one JSON line, e.g.
   `{"name":"hello","description":"says hi","protocol":1,"version":"0.1.0"}`, and
   `--default-config` with an example TOML;
2. reads one JSON message per line from stdin: first `init` (size, scale, orientation,
   computed style, its config, its location profile), then `resize`, `style` and mouse events
   (`mouseenter`, `mousemove`, `mousedown`, `mouseup`, `click`, `mouseleave`, `wheel`);
3. writes JSON lines to stdout: `{"type":"svg","svg":"<svg …>"}` whenever its picture
   changes, `{"type":"tooltip","text":"…"}` (or `null`), and `{"type":"log",…}`;
4. exits when stdin is closed.

Mouse positions are in your own SVG coordinates, and `targets` lists the `id`s of the
SVG elements under the pointer — give clickable things an id and you need no hit
testing code. See [plugins/examples/hello.sh](plugins/examples/hello.sh) (shell, 10
lines), [plugins/examples/mouse-echo](plugins/examples/mouse-echo) (Python, using
[plugin-sdk-python/dool_plugin.py](plugin-sdk-python/dool_plugin.py)) and the Rust SDK
in [crates/plugin-sdk](crates/plugin-sdk). The full protocol is in section 4 of the plan.

## Develop

```bash
nix develop
cargo build --workspace && cargo test --workspace && cargo clippy --workspace --all-targets
python3 -m pytest plugins/clock/tests
# try it with a throw-away config dir:
cargo run -p days-of-our-lives -- --config-dir /tmp/dool-test --log-level debug
```

`./run.sh [--release] [CONFIG_DIR] [BAR COMMAND / OPTIONS…]` does it all in one go: it
builds everything (entering `nix develop` if there is no working `cargo`), puts the
freshly built plugins first on `$PATH` and runs the bar with `--config-dir CONFIG_DIR`
(default `examples/left-clock`), ignoring `/etc/days-of-our-lives`. It passes
`--no-lock`, so it runs next to a bar that is already running:

```bash
./run.sh examples/multi-day --log-level debug
./run.sh examples/multi-day check-config
```

`./test.sh` runs every test: `cargo test` over the whole workspace (all SDK features)
and the Python plugins' pytest suites, entering `nix develop` the same way. `--clippy`
also lints; arguments after `--` go to `cargo test` (e.g. `./test.sh -- weather`).

Targets Hyprland 0.55 (Lua dispatcher syntax), GTK ≥ 4.12, gtk4-layer-shell ≥ 1.0.
Logs: stderr and `~/.local/state/days-of-our-lives/bar.log`.

## License

MIT
