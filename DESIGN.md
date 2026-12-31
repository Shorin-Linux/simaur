# simaur 的设计

> <sub>本文档由 Anthropic 的 Claude Opus 5.6 生成。</sub>

simaur 从 AUR 安装软件。它由一个 Rust 库和一个建立在库之上的命令组成。库把安装拆成独立的步骤，每一步的结果都交给调用者，由调用者决定是否继续。命令把这些步骤连起来，供脚本和其他语言的程序使用。

## 原则

- **库不做决定，也不询问。** 选用哪个软件包、是否安装被判定为不安全的软件包、是否移除冲突的软件包，都由调用者决定。
- **库不认识它的调用者。** 库不输出文字，错误是带类型的值，界面文字由调用者负责。
- **构建之前不运行 PKGBUILD 中的任何内容。** 版本和依赖只从 `.SRCINFO` 读取。
- **来自外部的内容都不可信。** 包括 AUR 的回答、构建文件、构建过程的输出和构建出的软件包。
- **以 root 身份执行的操作只有一种。** 就是「用 pacman 安装这些软件包，并标记安装原因」。执行之前会重新核对 pacman 将要做的事，超出计划就拒绝。
- **VAUR 只是补充。** VAUR 无法访问、返回无效内容或者没有响应时，全部内容改为从 AUR 取得，判定为「无法查询」。一次运行最多为它额外等待约 5 秒，失败之后不再连接它。反过来，如果它判定所有请求的软件包都安全，库就不再等待 AUR 的回答，因为构建文件正是它审查过的那个提交。
- **不刷新 pacman 的数据库。** 如果安装会使已安装的软件包单独升级，就报告「需要先更新系统」。

## 步骤

| 步骤 | 库 | 命令 |
|---|---|---|
| 1. 查询并制定计划，下载构建文件 | `plan` | `simaur plan`、`simaur fetch` |
| 2. 决定 | 调用者 | 询问一次，或者 `--yes` |
| 3. 安装软件库中的软件包 | `Plan::before`、`Root::run` | `simaur install` |
| 4. 构建 | `Plan::build` | 同上 |
| 5. 安装构建出的软件包 | `Plan::after`、`Root::run` | 同上 |
| 6. 移除仅用于构建的软件包 | `Root::end` | 同上 |

自己调用 pacman 的脚本可以使用 `simaur build`，它只进行步骤 1 和 4，见[只构建](#只构建)。

计划（`Plan`）包含全部构建文件的内容。步骤 4 使用的就是步骤 1 得到的内容，两者之间不会重新下载。

## 库

```rust
use std::process::Command;
use std::sync::atomic::AtomicBool;

let options = simaur::Options::new("/home/me/.cache/example".into());
let stop = AtomicBool::new(false); // 设为 true 即可中止任何一步

let plan = simaur::plan(&["downgrade".into()], &options, &stop)?;
for part in &plan.aur {
    println!("{} {:?}", part.recipe.base, part.recipe.verdict); // VAUR 的判定
    for file in &part.recipe.files { /* 供审查的构建文件 */ }
}

// 由调用者决定如何取得 root 权限，另一端运行 simaur::serve()。
let mut root = simaur::Root::start(Command::new("sudo").args(["simaur", "as-root"]), &stop)?;
if let Some(action) = plan.before() { root.run(&action, &stop, &mut |_| {})?; }
let mut built = vec![];
for n in 0..plan.aur.len() {
    plan.build(n, &mut built, &options, &stop, &mut |step| {})?; // 输出和进度
    if let Some(action) = plan.after(n, &built) { root.run(&action, &stop, &mut |_| {})?; }
}
root.end();
```

- `Options`：缓存目录，AUR 的地址，是否使用 VAUR，是否使用沙盒。AUR 的地址只能以 `https://` 开头，因为构建文件的完整性依赖于连接。`Options::new` 会检查沙盒是否可用。
- `Plan`：`names`（请求的名称）、`current`（已安装且无需更新）、`repository`（软件库中的软件包）、`aur`（按构建顺序排列的构建文件和软件包）、`remove`（因冲突而移除）。每个软件包都标明用途：`Asked`（请求安装）、`Needed`（运行时依赖）、`Build`（仅用于构建）。
- `Options::keeps`、`Plan::unasked`：默认情况下计划只列出要移除的已安装软件包，由调用者决定。如果没有人能看到计划，调用者可以设置 `keeps`，这时需要移除其他软件包的软件包无法安装，原因是 `Fail::Removes`。`Gone::automatic` 标明 pacman 更新系统时也会移除的软件包，它们不受影响。
- `Plan::save`、`Plan::load`：把计划和构建文件写入目录，以及重新读取。`Plan::id` 是全部内容的校验值，任何一个字节不同，校验值就不同。
- `Action`：一次 pacman 安装，包含软件包和安装原因、允许安装的全部内容、允许移除的软件包。必须同时安装的软件包在同一个 `Action` 中，例如互相依赖或者以精确版本互相绑定的软件包。自带 root 程序的调用者可以自己执行它，不使用 `Root`。
- `Options::partial`：无法安装的软件包和需要它的软件包放入 `Plan::left`，其余的照常制定计划。更新时始终如此。
- `Plan::without`：去掉计划中的某些软件包、需要它们的软件包和不再需要的依赖，例如你审查之后拒绝的软件包。它不连接 AUR，结果只包含原计划中的内容，依赖的提供者也与原计划相同。如果做不到，例如软件库已经更新，它就返回 `Changed`。
- `Options::rebuild`：已安装的 AUR 软件包也重新构建并安装。
- `Options::prefer`、`Plan::choices`：多个软件包提供同一个依赖时，库选择 pacman 默认的或者 AUR 中票数最多的，并列出其他可选的软件包。调用者可以指定另一个，然后重新制定计划，此时还没有构建任何内容。不显示这些内容的程序可以关闭 `Options::choices`，这样就不再查找软件库中其他可选的软件包，制定计划更快。
- `Options::history`：构建文件附带修改历史、与已安装版本相比的改动和 AUR 中的信息，供审查使用。默认只下载最新的提交。
- `Options::keep_sources`：保留下载的源文件。默认不保留，因为它们占用磁盘空间，而多数软件包的新版本需要新的源文件。PKGBUILD 可以改动保留的内容，所以每个软件包基础有单独的目录，沙盒内外也分开存放，这样沙盒中的 PKGBUILD 不能留下在沙盒外运行的内容。
- `Options::notes`、`Note`：有些构建文件构建出的版本低于它声明的版本，或者低于已安装的版本，例如上游撤回了提交。构建之前无法得知这一点，所以 `Plan::build` 通过 `Step::Made` 告诉调用者，调用者使用 `Note::keep` 把它记录在缓存中。没有这个记录时，同一个软件包每次更新都会重新构建。有些 `-git` 软件包的版本号中没有提交，`Note` 就记录它是从哪些提交构建的，以后与上游的最新提交比较。没有记录时，例如软件包由其他程序构建，库只能比较最新提交的日期和构建日期，因此可能漏掉在构建之后才推送的旧提交。
- `Options::settings`：使用调用者指定的 `makepkg.conf`。默认不使用用户自己的配置，因为库不查找它的调用者没有提到的文件。这个文件在沙盒外由 bash 读取，之后只有编译选项、`PACKAGER` 和 `OPTIONS` 传入构建。其他设置不传入：输出目录由库决定，`DLAGENTS` 和 `BUILDENV` 中的 ccache、distcc、签名需要访问用户的文件、密钥或者局域网，而这些正是沙盒要隔离的内容。
- `Options::recipes`、`recipes`：`recipes` 只下载指定软件包的构建文件，不查找依赖，供用户在安装之前阅读。把结果放入 `Options::recipes`，计划就使用这些已经阅读的内容，不再重新下载。
- `Options::again`：接连制定多个计划时，后一个计划使用它。每个计划都有完整的时间等待 VAUR，但 VAUR 失败之后不再连接它。
- `states`：`-git` 软件包的上游是否有新的提交，以及最新的提交。如果 AUR 或者上游没有回答，结果是 `Unknown`，它不表示没有新的提交，调用者应当保留以前的结果。`commit` 从版本号中取得构建时的提交。
- `sweep`：删除缓存中异常退出的程序留下的工作目录。库在第一次使用缓存时会自动删除它们，长时间运行的程序可以更早删除。
- `compare`、`fits`、`wish`：按照 pacman 的规则比较版本、检查依赖是否满足和拆分依赖。`does_more` 检查构建文件是否需要编译，`Info::fetcher` 返回构建时自行下载内容的工具，例如 npm 或 cargo。
- `Plan::lacks`：构建需要但现在没有安装的内容。计划制定之后，其他程序可能移除了构建依赖，调用者可以在构建之前检查。
- `Fail::Needs`：没有软件包满足某个依赖。软件包组的名称也属于这种情况，与 makepkg 相同：安装组中的全部软件包之后，pacman 仍然认为缺少这个依赖。
- `Plan::wants`、`Plan::awaits`、`Plan::done`：供自己安装软件包的调用者使用，分别是构建某些部分之前需要从软件库安装的依赖、构建某一部分之前需要安装的已构建软件包，以及现在可以安装的软件包。
- `Shelf`：保存构建出的软件包的目录。它记录每个软件包由哪份构建文件构建，因此下一次运行可以继续使用其中的软件包。
- `updates`：已安装的 AUR 软件包中有新版本的部分，包括 `-git` 软件包。`Updates::unchecked` 是未能检查的软件包；如果原因是 AUR 没有返回有效内容，`Updates::why` 就是这个错误。检查在约 30 秒后结束，那时还没有结果的软件包也在 `unchecked` 中。`-git` 软件包的上游从 Arch 在 GitHub 上的 AUR 镜像读取，一次请求包含所有软件包，因为 AUR 逐个返回构建文件，软件包较多时需要几十秒。只有版本与 AUR 相同的结果有效，其余的从 AUR 读取，同时最多 4 个请求。结果保存在缓存目录的 `recipes` 中，以 AUR 的地址、软件包基础、版本和 AUR 记录的修改时间为准。如果调用者使用的缓存目录在运行之后删除，但 `Options::notes` 保留，可以使用 `remember` 把这些结果保存在 `Options::notes` 旁边。一个计划最多包含 200 个构建文件（`MANY`），超过时返回 `Fail::Many`，调用者可以分批制定计划。
- `Step`、`Told`：构建和安装过程中告诉调用者的内容。`Step` 包含构建过程的输出、源文件已下载的字节数和速度、总字节数（如果服务器提供）、构建开始，以及需要记录的版本；`Told` 包含从软件库下载的字节数和总数、正在等待其他 pacman，以及从此不能再中止。
- `Fail`：出错的原因，例如 `Missing`、`Conflict`、`Outdated`、`Offline`、`Build`。

## 沙盒

安装了 bubblewrap 并且系统允许普通用户使用时，构建在沙盒中进行：看不到用户的文件，只能写入自己的工作目录；先在没有网络的情况下构建，确实需要网络时才提供，并且只能连接互联网，不能连接本机和局域网。AUR 中仅用于构建的依赖不会安装到系统，而是叠加在沙盒中。

如果用户设置了代理，域名由代理解析，simaur 无法得知它指向哪个地址。这时 simaur 只能根据名称拒绝 `localhost`、`*.localhost`、`*.local`、`*.internal`、不含点的名称，以及本机、局域网和写法不规范的 IP 地址。因此，如果一个公开的域名在代理那里指向局域网中的地址，并且代理允许连接，构建过程就可以连接这个地址。

没有沙盒时，构建与其他 AUR 助手相同，使用独立的 HOME，结束后终止残留的进程。计划中的 `sandbox` 说明使用哪种方式。使用 `--sandbox` 时，没有沙盒就停止。

## 只构建

`simaur build` 供自己调用 pacman 的脚本使用。这样的脚本可以显示 pacman 自己的软件包列表和问题，也可以只为 `pacman` 配置 `sudo`。它不安装任何内容，因此有些软件包需要等待调用者安装依赖。

simaur 不要求调用者按照固定的阶段运行。每次运行都尽可能多地构建，如果剩余的软件包需要先安装某些内容，就列出它们，退出代码为 17；调用者安装之后重新运行同一条命令，已构建的软件包直接从目录中取得。因此中断之后继续、构建失败之后重试，使用的也是同一种方式。在沙盒中，AUR 的构建依赖叠加在沙盒中，所以只有软件库中的依赖需要等待，而且全部依赖在开始构建之前一次列出。

是否已经安装构建出的软件包，根据 pacman 记录的构建时间和安装时间判断，因此调用者不需要告诉 simaur 它安装了什么。

## root 权限

`simaur as-root` 是以 root 身份运行的部分。它从标准输入读取 `Action`，软件包文件的内容也从标准输入传入，因此不接受任何路径。安装之前，它把 pacman 的计划和 `Action` 比较，并核对文件的 SHA-256。安装时它向 pacman 指定确切的版本，因此软件库的数据库在此期间更新时，pacman 不会安装另一个版本。只为构建而安装的软件包记录在 `/var/cache/simaur/tools`，在标准输入关闭时移除；如果中途断电，下一次运行时移除。已安装的软件包不会从「单独指定安装」变为「依赖」；用户请求安装的软件包不会被移除，即使它原来只为构建而安装。所有用户都可以读取这个记录，因此计划可以标明这样的软件包。

以 root 身份启动时，`simaur` 自己会切换为普通用户，只有启动这一部分以及写入只有 root 能写入的位置时才恢复 root 身份。构建进程不能恢复 root 身份。`--user 用户` 指定使用哪个用户；没有指定时使用临时用户，临时用户只在 simaur 自己的挂载命名空间中可见，结束后不留下任何内容。

## 命令

```text
simaur install 软件包…            安装，已安装且为最新版本时不做任何操作，aur/名称 表示只从 AUR 安装
simaur install --from 目录        安装 fetch 保存的内容
simaur plan 软件包…               显示将要执行的操作
simaur fetch 软件包… 目录         把计划和构建文件保存到目录
simaur build 软件包… 目录         构建 AUR 软件包并保存到目录，不进行安装
simaur build --from 目录 目录     构建 fetch 保存的内容
simaur updates                    列出可更新的 AUR 软件包
simaur update                     更新 AUR 软件包
```

| 选项 | 作用 |
|---|---|
| `--asdeps` | 指定的软件包标记为依赖 |
| `-k, --keep-going` | 跳过无法安装的软件包，继续处理其他软件包 |
| `--rebuild` | 重新构建已安装的 AUR 软件包 |
| `-y, --yes` | 不询问 |
| `--replace` | 与 `--yes` 一起使用，允许移除有冲突的已安装软件包 |
| `-q, --quiet` | pacman 和 makepkg 的输出写入日志 |
| `--json` | 以 JSON 输出，`install`、`build` 和 `update` 在结束时输出结果 |
| `--history` | JSON 中包含构建文件的修改历史 |
| `--skip 软件包` | 与 `--from` 一起使用，跳过审查后拒绝的 AUR 软件包，可多次使用 |
| `--only 软件包` | 与 `build --from` 一起使用，只构建这个 AUR 软件包 |
| `--id 校验值` | 与 `--from` 一起使用，内容不同时停止 |
| `--prefer 软件包` | 多个软件包提供同一个依赖时，选择这个软件包，可多次使用 |
| `--aur 地址` | 使用另一个 AUR 服务器 |
| `--no-vaur` | 不使用 VAUR |
| `--unsafe 软件包` | 允许安装被判定为不安全的软件包，可多次使用 |
| `--keep-sources` | 保留下载的源文件，供下一次构建使用 |
| `--makepkg-conf 文件` | 使用这个文件中的编译和打包选项 |
| `--sandbox` | 没有沙盒时停止 |
| `--sudo 程序` | 取得 root 权限的程序，默认为 `sudo` |
| `--user 用户` | 以 root 身份运行时，用于构建的用户 |

先审查、再安装同一份文件：

```bash
plan=$(simaur fetch --json downgrade ./review) || exit
# 审查 ./review 中的文件
simaur install --yes --from ./review --id "$(jq -r .id <<< "$plan")"
```

退出代码见 [docs/command.md](docs/command.md)，JSON 的格式见 [docs/json.md](docs/json.md)。
