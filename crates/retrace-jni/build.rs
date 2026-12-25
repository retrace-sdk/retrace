fn main() {
    println!("cargo:rerun-if-env-changed=CXXSTDLIB");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android")
        && std::env::var("CXXSTDLIB").as_deref() == Ok("c++_static")
    {
        println!("cargo:rustc-link-lib=static=c++abi");
    }
}
