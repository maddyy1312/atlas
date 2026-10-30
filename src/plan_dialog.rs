//! Native file pickers run away from the render thread. Paths are arguments,
//! never interpolated into shell code. The editable path remains a fallback.
use std::sync::mpsc;
pub fn pick(
    save: bool,
    ctx: eframe::egui::Context,
) -> mpsc::Receiver<Result<Option<String>, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = (|| -> Result<Option<String>, String> {
            #[cfg(target_os="macos")]
   let output=crate::process::command("osascript").args(["-e",if save{"POSIX path of (choose file name with prompt \"Export Atlas base plan\" default name \"My Base.atlasplan\")"}else{"POSIX path of (choose file with prompt \"Open Atlas base plan\")"}]).output();
            #[cfg(target_os="windows")]
   let output=crate::process::command("powershell").args(["-NoProfile","-STA","-Command",if save{"[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.SaveFileDialog; $d.Filter='Atlas base plans (*.atlasplan)|*.atlasplan'; $d.FileName='My Base.atlasplan'; if($d.ShowDialog() -eq 'OK'){[Console]::WriteLine($d.FileName)}"}else{"[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Filter='Atlas base plans (*.atlasplan)|*.atlasplan|All files (*.*)|*.*'; if($d.ShowDialog() -eq 'OK'){[Console]::WriteLine($d.FileName)}"}]).output();
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            let output = {
                let mut c = crate::process::command("zenity");
                c.arg("--file-selection").arg("--title=Atlas base plan");
                if save {
                    c.args([
                        "--save",
                        "--confirm-overwrite",
                        "--filename=My Base.atlasplan",
                    ]);
                }
                c.output()
            };
            let output = output
                .map_err(|e| format!("File picker unavailable. Enter a path instead. {e}"))?;
            if !output.status.success() {
                return Ok(None);
            }
            let p = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            Ok((!p.is_empty()).then_some(p))
        })();
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}
