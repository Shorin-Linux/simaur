# simaur

用于安装 AUR 软件包的 Rust 库和命令，把查询、下载、构建和安装拆成独立的步骤，供脚本和其他程序使用。

## 命令

```bash
simaur install fastfetch downgrade caffeine-ng   # 软件库和 AUR 中的软件包可以一起安装
simaur update                                    # 更新 AUR 软件包
simaur build downgrade ./packages                # 只构建，由你自己安装
```

运行 `simaur --help` 可以查看全部选项，详细说明见 [docs/command.md](docs/command.md)。

## 库

```rust
use std::process::Command;
use std::sync::atomic::AtomicBool;

fn main() -> Result<(), simaur::Fail> {
    let options = simaur::Options::new("/home/me/.cache/example".into());
    let stop = AtomicBool::new(false);
    let plan = simaur::plan(&["downgrade".into()], &options, &stop)?;
    // plan 包含全部软件包和构建文件，由你决定是否继续。
    let mut root = simaur::Root::start(Command::new("sudo").args(["simaur", "as-root"]), &stop)?;
    if let Some(action) = plan.before() { root.run(&action, &stop, &mut |_| {})?; }
    let mut built = vec![];
    for n in 0..plan.aur.len() {
        plan.build(n, &mut built, &options, &stop, &mut |_step| {})?;
        if let Some(action) = plan.after(n, &built) { root.run(&action, &stop, &mut |_| {})?; }
    }
    root.end();
    Ok(())
}
```

接口的说明见 [DESIGN.md](DESIGN.md)。

## 许可证

[MIT](LICENSE)
