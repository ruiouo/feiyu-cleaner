fn main() {
    // 图标是编译时写进 PE 资源的（Windows 任务栏、文件管理器都读它）。
    // Cargo 默认只在 build.rs 自己变动时才重跑，替换 icons/ 下的文件不会触发，
    // 表现就是「换了图标但 exe 里还是旧的」。显式声明一下依赖。
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    tauri_build::build()
}
