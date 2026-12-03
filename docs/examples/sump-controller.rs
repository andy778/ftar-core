// Controller firmware for the sump in docs/AI-EXAMPLE.md. Illustration only: not part of any crate.
//
// The board runs from mains and falls back to the backup battery. It reads one level sensor and drives
// both pump relays. `tick` runs every 100 ms.

const START_MAIN_MM: u32 = 300;
const START_BACKUP_MM: u32 = 400;
const BATTERY_MIN_VOLTS: f32 = 11.5;

pub trait Io {
    /// Water level from the single ultrasonic sensor, in mm above the sump floor.
    fn level_mm(&self) -> u32;
    fn mains_ok(&self) -> bool;
    fn battery_volts(&self) -> f32;
    fn set_main_relay(&mut self, on: bool);
    /// The state the main relay was last set to.
    fn main_relay(&self) -> bool;
    fn set_backup_relay(&mut self, on: bool);
}

pub fn tick(io: &mut impl Io) {
    let level = io.level_mm();

    // The main pump runs on mains only.
    io.set_main_relay(level > START_MAIN_MM && io.mains_ok());

    // The backup takes over only while the main pump is not running.
    let main_running = io.main_relay();
    let backup = level > START_BACKUP_MM && !main_running && io.battery_volts() > BATTERY_MIN_VOLTS;
    io.set_backup_relay(backup);
}
