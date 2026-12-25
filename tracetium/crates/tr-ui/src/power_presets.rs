//! The pre-assigned power ports of the Place menu (measured in the reference tool): each sets the style, the direction
//! and mostly the name of the next power port.
use crate::{SheetPlaceDefaults, Tool};

/// One pre-assigned power port.
pub struct Preset {
    pub label: &'static str,
    /// `None` = the last name stays.
    pub name: Option<&'static str>,
    /// The stored style ordinal ([`tr_render::power::STYLES`]).
    pub style: i32,
    /// 1 up, 3 down.
    pub direction: u8,
}

const fn preset(
    label: &'static str,
    name: Option<&'static str>,
    style: i32,
    direction: u8,
) -> Preset {
    Preset {
        label,
        name,
        style,
        direction,
    }
}

const UP: u8 = 1;
const DOWN: u8 = 3;

/// The first [`IN_MENU`] are in the Place menu itself, the others in its More Power Ports.
pub const PRESETS: [Preset; 11] = [
    preset("Power Port GND", Some("GND"), 4, DOWN),
    preset("Power Port VCC", Some("VCC"), 2, UP),
    preset("Power Port +12", Some("+12"), 2, UP),
    preset("Power Port +5", Some("+5"), 2, UP),
    preset("Power Port -5", Some("-5"), 2, DOWN),
    preset("Arrow Style", None, 1, UP),
    preset("Wave Style", None, 3, UP),
    preset("Bar Style", None, 2, UP),
    preset("Circle Style", None, 0, UP),
    preset("Signal Ground", Some("GND"), 5, DOWN),
    preset("Earth", Some("GND"), 6, DOWN),
];

pub const IN_MENU: usize = 2;

impl Preset {
    /// Make this the next power port and give the tool that places it.
    pub fn start(&self, d: &mut SheetPlaceDefaults) -> Tool {
        if let Some(name) = self.name {
            d.power_port = name.into();
        }
        d.power_style = self.style;
        d.power_direction = self.direction;
        d.power_tool()
    }
}

impl SheetPlaceDefaults {
    /// Place › Power Port: it repeats the last style, name and direction.
    pub fn power_tool(&self) -> Tool {
        Tool::PowerPort(self.power_direction & 3)
    }
}
