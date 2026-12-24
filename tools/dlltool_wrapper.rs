// Workaround for building x86_64-pc-windows-gnu with Rust's bundled
// dlltool on this machine.
//
// rustc invokes dlltool with `--temp-prefix <dll>:`; that temp name cannot
// be created reliably by the GNU dlltool build, and its default assembler
// lookup also fails. This wrapper removes --temp-prefix and supplies the
// explicit assembler path via `-S`.
use std::ffi::OsString;
use std::process::Command;

fn main() {
    let real = std::env::var_os("MTS_REAL_DLLTOOL").expect("MTS_REAL_DLLTOOL not set");
    let assembler = std::env::var_os("MTS_REAL_AS").expect("MTS_REAL_AS not set");
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();

    let mut filtered = Vec::with_capacity(args.len() + 2);
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--temp-prefix" {
            i += 2;
            continue;
        }
        filtered.push(args[i].clone());
        i += 1;
    }
    filtered.push(OsString::from("-S"));
    filtered.push(assembler);

    let status = Command::new(real)
        .args(&filtered)
        .status()
        .expect("failed to start dlltool");
    std::process::exit(status.code().unwrap_or(1));
}
