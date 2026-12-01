//! Embute o ícone do átomo no executável do Windows (aparece no Explorer, na barra de tarefas
//! e nos atalhos). O `assets/battomic-desk.ico` é gerado pelo próprio app:
//! `battomic-desk.exe --write-icon assets/battomic-desk.ico`.

fn main() {
    println!("cargo:rerun-if-changed=assets/battomic-desk.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/battomic-desk.ico");
        res.set("ProductName", "B_Attomic Desk");
        res.set("FileDescription", "B_Attomic Desk");
        if let Err(e) = res.compile() {
            println!("cargo:warning=sem ícone no executável: {e}");
        }
    }
}
