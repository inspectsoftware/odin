fn main() {
    println!("cargo:rerun-if-changed=assets/odin.ico");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/odin.ico");
    resource.set("ProductName", "Odin");
    resource.set("FileDescription", "Odin");
    resource.set("CompanyName", "Atoma Labs");
    if let Err(error) = resource.compile() {
        println!("cargo:warning=The icon was not added: {error}");
    }
}
