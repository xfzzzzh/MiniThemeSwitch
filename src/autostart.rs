use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "MiniThemeSwitch";

/// Point the HKCU Run value at the currently running executable.
pub fn sync(enabled: bool) {
    let result = (|| -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu
            .open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE | KEY_QUERY_VALUE)
            .map_err(|e| e.to_string())?;
        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let value = format!("\"{}\" --tray", exe.display());
            let _: () = key
                .set_value(VALUE_NAME, &value)
                .map_err(|e| e.to_string())?;
        } else if key.get_value::<String, _>(VALUE_NAME).is_ok() {
            let _ = key.delete_value(VALUE_NAME);
        }
        Ok(())
    })();

    if let Err(err) = result {
        crate::logging::write(&format!("autostart sync failed: {err}"));
    }
}
