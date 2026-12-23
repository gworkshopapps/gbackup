//! The icon and the name Windows shows for the program.
fn main() {
    println!("cargo:rerun-if-changed=../../scripts/windows/gbackup.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../scripts/windows/gbackup.ico")
        .set("ProductName", "GBackup")
        .set("FileDescription", "GBackup command line")
        .set("CompanyName", "GWorkshop")
        .compile()
        .expect("the icon could not be put into the program");
}
