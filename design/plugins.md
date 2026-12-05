# analog clock

I wrote py-analogue-clock that renders an svg clockface.
this plugin should use that library to render a clock.

plugin should have options for positioning.

# day calendar
Plugin should have a timeline for the day.

user specifies ics links with colors for each link.

the day should progress like a progress bar, indicated by a line running across the calendar events.

# virtual desktop switcher

a grid of the currently active (hyprland) virtual desktops/ workspaces. 
grid of firtual desktops width/height should be specifyable.
windows on each desktop should be visible as tiny rectangles in each virtual desktop

clicking on a workspace should switch to that workspace.

# running applications on current workspace.

show an icon for each window on currently active workspace.

should be able to specify gridsize for the icons.

# weather

the weather at a geolocation given in the config (gps coordinates, or a city/suburb name).
use an appropriate public weather service. update every fifteen minutes by default (settable).
units celsius by default (settable).

like the day-display it uses an svg template: show the weather with an appropriate icon
(publicly available icons). the template should handle the min, max and current temperature.

on hover: a short weather report, e.g. "high uv, cloudy with 60% chance of thundershowers late afternoon".
