fn main() {
    println!("cargo:rustc-link-arg-cdylib=/DELAYLOAD:triton-probe-delayed.dll");
    println!("cargo:rustc-link-lib=delayimp");
}
