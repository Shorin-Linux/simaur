# simaur 命令

> <sub>本文档由 Anthropic 的 Claude Opus 5.6 生成。</sub>

## 安装软件包

软件包可以来自 AUR，也可以来自软件库。你可以把它们写在同一条命令中：

```bash
simaur install fastfetch downgrade caffeine-ng
```

如果软件库和 AUR 中有同名的软件包，simaur 就安装软件库中的那一个。如果你需要 AUR 中的那一个，请在名称前加上 `aur/`，例如 `aur/downgrade`。

simaur 先显示安装计划，然后询问一次。确认之后，它依次安装依赖、构建并安装 AUR 软件包，最后移除只用于构建的依赖。如果系统中没有 `base-devel`，并且构建过程需要编译，simaur 也把它作为构建依赖安装。只需要打包的软件包仅使用 `fakeroot` 和 `binutils`。

已安装的软件包不会重新安装，因此脚本可以重复运行同一条命令：

- 软件库中的软件包只要已安装就跳过，即使软件库中有新版本。更新软件库中的软件包请使用 `pacman -Syu`。
- AUR 软件包在已安装的版本不低于 AUR 中的版本时跳过。`-git` 软件包还会检查上游是否有新的提交。如果未能检查是否有新版本，例如无法连接 AUR 或者上游，simaur 也会跳过已安装的软件包，并列出未能检查的软件包。退出代码不受影响。

你指定的软件包会标记为单独指定安装，其他软件包标记为依赖。如果你指定的软件包已经作为依赖安装，simaur 只更改它的标记，因此它不会在构建完成后或者清理孤立软件包时被移除。更新软件包时，标记不变。

使用 `--rebuild` 可以重新构建并安装已安装的 AUR 软件包，例如它使用的库更新之后。它只对你指定的 AUR 软件包有效，并且不比较版本，因此如果 AUR 中的版本较旧，也会安装较旧的版本。如果无法连接 AUR，simaur 不会跳过这些软件包，而是报告网络错误。

使用 `--asdeps` 可以把你指定的软件包也标记为依赖。这时，已安装的软件包保留原来的标记。如果其中有软件包只是另一个正在运行的 simaur 用于构建的，它在构建完成后也不会移除。

名称也可以是软件包组，例如 `xorg-apps`。如果没有同名的软件包，但是软件库中有软件包提供这个名称，simaur 就安装提供它的软件包。如果无法连接 AUR，simaur 不能确定其中是否有同名的软件包，这时它不会用其他软件包代替，而是报告网络错误。

## 选择依赖的提供者

有些依赖可以由多个软件包提供，例如 `java-runtime`。simaur 按以下规则选择：

- 如果软件库中有提供者，就选择 pacman 默认的那一个。
- 如果只有 AUR 中有提供者，就选择票数最多的那一个。

安装计划会列出其他可选的软件包。如果你希望使用其中的另一个，请使用 `--prefer` 指定它，例如用体积较小的运行环境代替完整的 JDK：

```bash
simaur install --prefer jre21-openjdk jdownloader2
```

## 有冲突的已安装软件包

如果新的软件包与已安装的软件包冲突，安装它就需要移除已安装的那一个。安装计划会列出要移除的软件包，你同意安装计划之后，simaur 才会移除它们。

使用 `--yes` 时，没有人看到安装计划，所以 simaur 不移除它们：`install` 在构建之前停止，退出代码为 16；`update` 跳过需要移除它们的软件包，继续更新其他软件包。如果你允许移除，请使用 `--replace`：

```bash
simaur install --yes --replace caffeine-ng
```

以下情况不需要 `--replace`：

- 软件库声明新的软件包替代已安装的软件包，`pacman -Syu` 也会这样替换。
- 两个软件包来自同一份构建文件，而且新版本的构建文件不再生成已安装的那一个，例如新版本把它们合并成了一个。

这两种情况下，新的软件包沿用已安装软件包的安装原因。如果新的软件包只用于构建，完成后就要移除，仍然需要 `--replace`。

## 无法安装的软件包

同时安装多个软件包时，如果其中一个无法安装，结果取决于原因：

- 构建之前就能发现的问题，包括软件包不存在、找不到依赖、与其他软件包冲突、构建文件无效、不支持当前的处理器架构，以及 VAUR 判定为不安全。使用 `--yes` 时，还包括需要移除已安装的软件包。这时 simaur 不进行任何安装。
- 某个 AUR 软件包构建失败，或者构建之后无法安装。这时 simaur 继续安装其他软件包，最后列出未安装的软件包。

如果你希望第一种情况下也继续安装，请使用 `--keep-going`。simaur 会跳过有问题的软件包和需要它的软件包，安装其余的软件包，最后列出跳过的软件包和原因：

```bash
simaur install --keep-going fastfetch downgrade no-such-package
```

无论是否使用 `--keep-going`，只要有软件包未安装，[退出代码](#退出代码)就不是 0。`plan` 和 `fetch` 不进行安装，因此使用 `--keep-going` 时，只要还有可以安装的软件包，它们的退出代码就是 0。

## 在脚本中使用

脚本没有终端可以询问，因此需要使用 `--yes`：

```bash
simaur install --yes fastfetch downgrade caffeine-ng
```

使用 `--quiet` 可以把 pacman 和 makepkg 的输出写入日志，只显示 simaur 自己的消息。日志保存在缓存目录的 `log` 中，simaur 只保留最近 10 份。如果出错，simaur 会显示日志的路径，其中也包含未能取得 root 权限的原因。

使用 `--json` 可以在结束时得到结果，其中包括已安装、跳过和安装失败的软件包以及原因：

```bash
simaur install --yes --quiet --json --keep-going fastfetch downgrade no-such-package
```

格式见 [json.md](json.md#安装和更新的结果)。

## 审查构建文件

`simaur fetch` 把安装计划和构建文件保存到一个新目录。每个软件包基础（pkgbase）的构建文件在同名的子目录中，安装计划在 `plan.json` 中：

```bash
simaur fetch downgrade yay-bin ./review
```

审查之后，使用 `--from` 安装这个目录中的内容。如果目录中的文件与保存时不同，simaur 就停止：

```bash
simaur install --from ./review
```

如果其他程序也能写入这个目录，请同时使用 `--id`。它的值是 `simaur fetch --json` 输出的 `id`，代表安装计划和全部构建文件的内容：

```bash
plan=$(simaur fetch --json downgrade ./review) || exit
simaur install --yes --from ./review --id "$(jq -r .id <<< "$plan")"
```

如果你只拒绝其中的一部分软件包，请使用 `--skip` 跳过它们。simaur 也会跳过需要它们的软件包，以及不再需要的依赖：

```bash
simaur install --from ./review --skip yay-bin
```

simaur 只安装保存的计划中的内容。如果软件库在保存之后已经更新，并且其中的软件包与计划不同，simaur 就停止，你需要重新运行 `simaur fetch`。

如果你希望审查时参考构建文件的修改历史，例如与已安装版本相比的改动，请同时使用 `--json` 和 `--history`。simaur 这时会下载完整的历史，因此需要更长的时间。

JSON 的格式见 [json.md](json.md)。

`simaur fetch` 保存的安装计划说明是否使用沙盒。如果计划使用沙盒，但是安装时沙盒不可用，simaur 就停止。

## 只构建，不安装

`simaur build` 构建 AUR 软件包，把构建出的软件包保存到最后指定的目录。它不安装任何内容，也不使用 root 权限，因此适合自己调用 pacman 的脚本：

```bash
simaur build downgrade yay-bin ./packages
```

指定的名称只在 AUR 中查找，已安装并且无需更新的软件包不会构建。如果你需要重新构建它们，请使用 `--rebuild`。

构建需要的依赖由你安装。如果需要先安装依赖，simaur 就列出它们，退出代码为 17。你安装之后重新运行同一条命令，simaur 就从停止的位置继续：

- 软件库中的依赖总是需要先安装，simaur 在开始构建之前一次列出全部依赖。
- 在沙盒中构建时，AUR 中的依赖不需要先安装。因此最多安装两次：构建之前安装软件库中的依赖，构建之后安装全部软件包。
- 在沙盒外构建时，如果一个软件包需要另一个 AUR 软件包，就需要先安装已构建的那一个。

以下脚本适用于全部情况。如果 simaur 再次要求安装相同的软件包，说明它们没有安装成功，例如你在 pacman 中选择了不安装 `IgnorePkg` 列出的软件包，这时脚本就停止：

```bash
before=
while :; do
    result=$(simaur build --json downgrade yay-bin ./packages); code=$?
    mapfile -t lacks < <(jq -r '.lacks[]' <<< "$result")
    mapfile -t files < <(jq -r '.packages[].file' <<< "$result")
    if [ $code = 17 ]; then
        now="${lacks[*]} ${files[*]}"
        if [ "$now" = " " ] || [ "$now" = "$before" ]; then echo "未能安装：$now" >&2; exit 1; fi
        before=$now
    fi
    # 尚未安装的依赖，安装之后标记为依赖。
    mapfile -t deps < <(jq -r '.packages[] | select(.for != "asked").name' <<< "$result" | xargs -r pacman -T)
    if [ ${#lacks[@]} -gt 0 ]; then sudo pacman -S --needed --asdeps "${lacks[@]}" || exit; fi
    if [ ${#files[@]} -gt 0 ]; then sudo pacman -U "${files[@]}" || exit; fi
    if [ ${#deps[@]} -gt 0 ]; then sudo pacman -D --asdeps "${deps[@]}"; fi
    [ $code = 17 ] || exit $code
done
```

`packages` 只包含现在需要安装的软件包，格式见 [json.md](json.md#构建的结果)。同样的内容也保存在目录中的 `packages.json`。

再次运行时，如果构建文件没有改变，目录中已有的软件包就不会重新构建，被中断或者有软件包构建失败之后也是如此。如果系统在此期间更新过，请先删除这个目录，因为已构建的软件包使用的是更新之前的库。同一个目录不能由两个 simaur 同时使用。

以 root 身份运行时，请使用其他用户不能写入的目录，例如 `/root` 中的目录。如果其他用户能写入这个目录，他们就可以替换软件包，而你会以 root 身份安装它们。

使用 `--from` 可以构建 `simaur fetch` 保存的内容，`--id` 和 `--skip` 的作用与 `install` 中相同。如果你的程序自己显示进度，可以使用 `--only` 按照安装计划中的顺序逐个构建：

```bash
simaur build --json --from ./review --only yay-bin ./packages
```

## 更新 AUR 软件包

```bash
simaur updates
simaur update
```

`simaur updates` 只列出可更新的软件包，`simaur update` 更新它们。两者都会检查 `-git` 软件包的上游是否有新的提交。`pacman.conf` 中 `IgnorePkg` 列出的软件包不会更新。

检查 `-git` 软件包时，simaur 需要知道它们使用哪些上游仓库。simaur 从 [Arch 在 GitHub 上的 AUR 镜像](https://github.com/archlinux/aur)读取这些信息，一次请求就能得到所有软件包的信息。最近一小时内更新过的软件包和镜像中没有的软件包从 AUR 读取。simaur 会保存读取的结果，构建文件没有变化的软件包在 30 天内不需要重新读取。镜像只用于检查更新，构建文件始终从 VAUR 或者 AUR 下载。使用 `--aur` 指定服务器时，simaur 不使用镜像。

如果 AUR 或者上游没有返回某些 `-git` 软件包的信息，simaur 会列出未能检查的软件包，照常处理其他软件包，退出代码不受影响。simaur 最多等待一个上游约 10 秒，整个检查最多约 30 秒。如果无法连接 AUR，simaur 仍然检查 VAUR 中的软件包，并把其他软件包列为未能检查。如果 AUR 和 VAUR 都没有返回任何软件包的信息，命令就停止，退出代码为 7。如果 AUR 因为请求过多而拒绝回答，simaur 会说明原因，并停止读取其他构建文件，已经读取的结果在下一次检查时仍然有效。

如果某个软件包无法更新，例如找不到新版本需要的依赖，simaur 会跳过它，更新其他软件包，最后列出跳过的软件包和原因。如果可更新的软件包很多，simaur 会分批更新，每一批都有自己的安装计划。

如果上游撤回了提交，构建出的版本可能低于已安装的版本。这时 simaur 保留已安装的版本，退出代码为 8，并且在上游或者构建文件改变之前不再重新构建它。如果你仍然希望安装较旧的版本，请使用 `simaur install --rebuild`。

软件库中的软件包请使用 `pacman -Syu` 更新。请先更新软件库中的软件包，再运行 `simaur update`，因为新版本的 AUR 软件包是用已安装的库构建的。

## 不安全的软件包

[VAUR](https://vaur.butterfly.so) 会审查 AUR 软件包的构建文件。对于它判定为安全的软件包，simaur 使用它审查过的版本；其他软件包从 AUR 下载，安装计划会显示 VAUR 的判定。

simaur 默认不安装 VAUR 判定为不安全的软件包。如果你确认要安装，请使用 `--unsafe` 指定它：

```bash
simaur install --unsafe 软件包 软件包
```

VAUR 无法访问时，你仍然可以使用 simaur。simaur 最多为 VAUR 等待约 5 秒，然后在这次运行中不再连接它，并使用 AUR 中的构建文件继续。这时安装计划会显示「无法查询 VAUR 的判定」，simaur 还会列出没有判定的软件包。使用 `--yes` 时，这些软件包也会安装。

如果你不希望使用 VAUR，请使用 `--no-vaur`。simaur 这时不连接 VAUR，全部构建文件都从 AUR 下载，也不会拒绝任何软件包。

## 使用其他 AUR 服务器

simaur 默认使用 `https://aur.archlinux.org`。你可以使用 `--aur` 指定另一个提供相同接口的服务器，地址必须以 `https://` 开头：

```bash
simaur install --aur https://aur.example.org --no-vaur 软件包
```

VAUR 只审查官方 AUR 中的软件包。它的判定按照软件包的名称查询，因此如果另一个服务器中有同名但是内容不同的软件包，请同时使用 `--no-vaur`。

## 构建

simaur 不运行 PKGBUILD 中的 `check()`，也不安装只用于测试的依赖（`checkdepends`），因为运行测试通常比构建本身更久，而且有些测试只能在发布者的环境中通过。

### 保留源文件

simaur 默认在构建之后删除下载的源文件。如果你经常重新构建同一个软件包，或者软件包的源文件很大，请使用 `--keep-sources` 保留它们：

```bash
simaur update --keep-sources
```

源文件保存在缓存目录中，每个软件包基础一个子目录。下一次使用这个选项时，makepkg 只下载缺少的文件，并且只获取 Git 仓库中新的提交。simaur 只保留构建文件列出的内容，因此旧版本的源文件会自动删除。如果保留的文件已损坏或者与校验和不符，simaur 会重新下载。

### 使用你自己的 makepkg 配置

simaur 默认只使用系统的 `/etc/makepkg.conf`。如果你希望使用自己的编译选项，请使用 `--makepkg-conf` 指定配置文件：

```bash
simaur install --makepkg-conf ~/.makepkg.conf 软件包
```

simaur 使用其中的 `MAKEFLAGS`、`NINJAFLAGS`、`CFLAGS`、`CXXFLAGS`、`CPPFLAGS`、`LDFLAGS`、`LTOFLAGS`、`RUSTFLAGS`、`PACKAGER` 和 `OPTIONS`，忽略其他设置。以 root 身份运行时，simaur 以用于构建的用户读取这个文件，因此这个用户需要有读取权限。

## 沙盒

如果安装了 bubblewrap，simaur 就在沙盒中构建。构建过程看不到你的文件，也不能连接本机和局域网。使用代理时，域名由代理解析，simaur 只能拒绝名称或 IP 地址明确属于本机或局域网的连接。来自 AUR 的构建依赖不会安装到系统中。

如果没有安装 bubblewrap，或者系统不允许普通用户使用命名空间（例如在 chroot 中），simaur 就在沙盒外构建，并显示一条提示。如果你要求必须使用沙盒，请使用 `--sandbox`，沙盒不可用时 simaur 就停止。它与 `--from` 一起使用时，如果保存的安装计划不使用沙盒，simaur 也会停止。

## root 权限

以普通用户运行时，simaur 使用 `sudo` 取得 root 权限，整个过程只需要输入一次密码。pacman 的数据库如果是被中断的操作锁定的，simaur 会在构建之前报告。你可以使用 `--sudo` 指定其他程序，例如 `run0` 或者 `doas`，也可以附带参数：

```bash
simaur install --yes --sudo "sudo -n" downgrade
```

你也可以直接以 root 身份运行 simaur，例如在 `arch-chroot` 中。此时构建仍然由普通用户进行。`--user` 指定这个用户；如果没有指定，simaur 就使用一个临时用户，结束后不会留下这个用户的任何内容：

```bash
simaur install --yes --user me downgrade
```

## 选项

| 选项 | 命令 | 作用 |
|---|---|---|
| `-y`, `--yes` | `install`、`update` | 不询问，直接安装 |
| `--replace` | `install`、`update` | 与 `--yes` 一起使用，允许移除有冲突的已安装软件包 |
| `-q`, `--quiet` | `install`、`update`、`build` | 将 pacman 和 makepkg 的输出写入日志 |
| `--asdeps` | `install`、`plan`、`fetch` | 将指定的软件包标记为依赖，已安装的软件包保留原来的标记 |
| `--rebuild` | `install`、`plan`、`fetch`、`build` | 重新构建已安装的 AUR 软件包 |
| `-k`, `--keep-going` | `install`、`plan`、`fetch`、`build` | 跳过无法安装的软件包，继续处理其他软件包。`update` 始终如此 |
| `--prefer 软件包` | `install`、`plan`、`fetch`、`build`、`update` | 有多个软件包提供同一个依赖时，选择这个软件包，可多次使用。没有用到时，它不起作用 |
| `--aur 地址` | `install`、`plan`、`fetch`、`build`、`updates`、`update` | 使用这个 AUR 服务器，不能与 `--from` 一起使用 |
| `--no-vaur` | `install`、`plan`、`fetch`、`build`、`updates`、`update` | 不使用 VAUR，不能与 `--from` 一起使用 |
| `--unsafe 软件包` | `install`、`build`、`update` | 允许使用 VAUR 判定为不安全的软件包，可多次使用 |
| `--keep-sources` | `install`、`build`、`update` | 保留下载的源文件，供下一次构建使用。以 root 身份运行时不能使用 |
| `--makepkg-conf 文件` | `install`、`build`、`update` | 使用这个文件中的编译和打包选项 |
| `--sandbox` | `install`、`plan`、`fetch`、`build`、`update` | 沙盒不可用时停止 |
| `--sudo 程序` | `install`、`update` | 用于取得 root 权限的程序，默认为 `sudo` |
| `--user 用户` | 全部 | 以 root 身份运行时，用于构建的用户 |
| `--from 目录` | `install`、`build` | 使用 `simaur fetch` 保存的内容 |
| `--only 软件包` | `build` | 与 `--from` 一起使用，只构建这个 AUR 软件包。它需要的 AUR 软件包必须已经构建 |
| `--skip 软件包` | `install`、`build` | 与 `--from` 一起使用，跳过这个 AUR 软件包，可多次使用 |
| `--id 校验值` | `install`、`build` | 与 `--from` 一起使用，保存的内容有改动时停止 |
| `--json` | `install`、`plan`、`fetch`、`build`、`updates`、`update` | 以 JSON 格式输出 |
| `--history` | `plan`、`fetch` | 与 `--json` 一起使用，输出中包含构建文件的修改历史和 AUR 中的信息 |

## 退出代码

| 代码 | 含义 |
|---|---|
| 0 | 成功，或者没有需要安装的内容 |
| 1 | 其他错误 |
| 2 | 命令或选项有误 |
| 3 | 你没有同意安装，或者没有终端可以询问并且没有使用 `--yes` |
| 4 | 未找到软件包 |
| 5 | 软件包被 VAUR 判定为不安全，并且没有使用 `--unsafe` 指定 |
| 6 | 找不到依赖，或者与其他软件包冲突 |
| 7 | 网络错误 |
| 8 | 有软件包构建失败，或者构建出的版本低于已安装的版本。可以安装的其他软件包已安装 |
| 9 | 未取得 root 权限 |
| 10 | pacman 的数据库已被锁定，并且没有正在运行的 pacman |
| 11 | 磁盘空间不足 |
| 12 | 内容与计划不符，例如 `--from` 的目录有改动 |
| 13 | 需要先更新系统，或者 pacman 还没有下载软件库的数据库 |
| 14 | 使用了 `--sandbox` 或者保存的安装计划需要沙盒，但是沙盒不可用；或者 `--sandbox` 与不使用沙盒的安装计划一起使用 |
| 15 | 构建文件无效 |
| 16 | 需要移除已安装的软件包，并且使用了 `--yes` 而没有使用 `--replace` |
| 17 | 使用 `build` 时，需要先安装依赖才能继续构建 |
| 130 | 已取消 |

如果有多个软件包未安装，退出代码表示第一个构建或安装失败的原因。如果没有软件包构建或安装失败，它表示第一个跳过的软件包的原因。

## 文件

- `~/.cache/simaur`：缓存目录，使用环境变量 `XDG_CACHE_HOME` 可以更改位置。以 root 身份运行时，缓存目录是 `/var/cache/simaur`。simaur 没有运行时，你可以随时删除它。如果 simaur 被强制终止，它会在下一次运行时清理留下的工作目录。
- `~/.cache/simaur/made`：记录构建出的版本低于构建文件或者已安装版本的软件包，这样 simaur 不会重复构建它们。以 root 身份运行时，它是 `/var/cache/simaur/made`。
- `~/.cache/simaur/recipes`：记录 `-git` 软件包使用的上游仓库。以 root 身份运行时，它是 `/var/cache/simaur/recipes`。
- `~/.cache/simaur/sources`、`~/.cache/simaur/sources-open`：使用 `--keep-sources` 时保留的源文件，分别用于在沙盒中和沙盒外构建的软件包。
- `/var/cache/simaur/tools`：记录只为构建而安装的软件包。如果安装中途断电，simaur 下一次安装软件包时会移除它们。
