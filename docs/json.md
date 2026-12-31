# JSON 格式

> <sub>本文档由 Anthropic 的 Claude Opus 5.6 生成。</sub>

`plan`、`fetch`、`build`、`updates`、`install` 和 `update` 使用 `--json` 时，向标准输出写入一行 JSON，出错和取消时也是如此。提示和错误信息写入标准错误。

`format` 是格式的版本，目前为 `1`。已有字段的含义改变时，这个数字会增加；增加新的字段时，它保持不变，因此请忽略你不认识的字段。

## 安装计划

`plan` 和 `fetch` 输出同一种内容，`fetch` 还会把它保存为目录中的 `plan.json`：

```json
{
  "format": 1,
  "id": "bdb849ee7d4e19dd517174fc961a8961f8730c9d2e002dd7cae391a06b03ff71",
  "vaur": true,
  "download": 345372,
  "sandbox": true,
  "asdeps": false,
  "rebuild": false,
  "names": ["caffeine-ng"],
  "current": [{ "name": "python-ewmh", "version": "0.1.6-8" }],
  "mark": [{ "name": "python-ewmh", "version": "0.1.6-8" }],
  "repository": [
    { "repo": "extra", "name": "scdoc", "version": "1.11.5-1", "size": 15525, "for": "build" }
  ],
  "aur": [
    {
      "base": "caffeine-ng",
      "version": "4.3.2-2",
      "moving": false,
      "url": "https://vaur.butterfly.so/caffeine-ng.git",
      "commit": "e73d0950f8156320996ce22950e9b47a855a5f85",
      "verdict": "safe",
      "danger": 1,
      "reason": "",
      "packages": [{ "name": "caffeine-ng", "for": "asked" }],
      "needs": ["python-pulsectl"],
      "files": [{ "path": "PKGBUILD", "size": 1542, "runs": false }],
      "lacks": ["scdoc"]
    }
  ],
  "remove": [{ "name": "caffeine", "version": "2.9-1", "by": "caffeine-ng", "automatic": false }],
  "left": [{ "name": "no-such-package", "error": { "kind": "missing", "names": ["no-such-package"] } }],
  "choices": [
    {
      "need": "opengl-driver",
      "by": "libglvnd",
      "from": [
        { "repo": "extra", "name": "mesa", "version": "1:26.3.3-1", "votes": 0 },
        { "repo": "extra", "name": "nvidia-utils", "version": "620.85.02-1", "votes": 0 }
      ]
    }
  ],
  "unchecked": []
}
```

| 字段 | 含义 |
|---|---|
| `id` | 安装计划和全部构建文件的校验值，可以传给 `simaur install --from 目录 --id` |
| `vaur` | 是否查询 VAUR 的判定。使用 `--no-vaur` 时为 `false`，这时 `verdict` 都是 `unknown` |
| `download` | 需要从软件库下载的字节数 |
| `sandbox` | 是否在沙盒中构建 |
| `asdeps` | 请求安装的软件包是否标记为依赖。更新时也是 `true`，已安装的软件包保留原来的标记 |
| `rebuild` | 是否重新构建已安装的 AUR 软件包 |
| `names` | 请求安装的名称，不包含跳过的软件包 |
| `current` | 其中已安装并且无需更新的软件包 |
| `mark` | `current` 中目前标记为依赖、将要标记为单独指定安装的软件包。如果 `asdeps` 为 `true`，它是 `current` 中目前只用于另一个构建、将要保留的软件包 |
| `repository` | 要从软件库安装的软件包，`size` 是需要下载的字节数 |
| `aur` | 要从 AUR 安装的软件包，按构建顺序排列，每一项是一个软件包基础 |
| `remove` | 因为与 `by` 冲突而要移除的已安装软件包。如果 `automatic` 为 `false`，请先让用户确认，然后在安装时使用 `--replace`。如果它为 `true`，`by` 会保留在系统中，而且它在软件库中声明替代这个软件包，或者两者来自同一份构建文件，这份构建文件不再生成被移除的软件包 |
| `left` | 使用 `--keep-going` 时跳过的软件包，`error` 的格式见[错误](#错误) |
| `choices` | 可以由多个软件包提供的依赖。`by` 是需要它的软件包，如果它是你请求安装的名称，就是空字符串。`from` 的第一项是计划选用的软件包，其余的可以用 `--prefer` 选择。AUR 中的软件包 `repo` 为 `aur`，`votes` 是票数 |
| `unchecked` | `current` 中未能检查是否有新版本的软件包，例如无法连接 AUR |

`left`、`choices` 和 `unchecked` 只用于显示。它们不影响 `id`，`install --from` 也不读取它们，安装结果中的 `left` 不包含 `fetch` 跳过的软件包。如果你需要显示它们，请保留 `fetch` 的输出。

`for` 表示软件包的用途：

- `asked`：你请求安装的软件包。
- `needed`：运行时需要的依赖。
- `build`：只用于构建，完成后移除。如果 `sandbox` 为 `true`，`aur` 中的这类软件包不会安装到系统中。

`aur` 中的其他字段：

| 字段 | 含义 |
|---|---|
| `version` | 构建文件中的版本 |
| `moving` | 从上游的最新提交构建，实际版本在构建时确定，通常是 `-git` 软件包 |
| `url`、`commit` | 构建文件所在的 Git 仓库和提交 |
| `verdict` | VAUR 的判定：`safe`（安全）、`unsafe`（不安全）、`new`（尚未审查）、`unknown`（没有判定，因为 VAUR 无法访问或者没有返回有效的内容） |
| `danger` | VAUR 评定的危险等级，从 1 到 10。判定为安全的软件包也有等级。`0` 表示没有等级 |
| `reason` | 判定为不安全的原因，否则为空字符串 |
| `needs` | 构建或运行时需要的软件包基础，它们也在 `aur` 中。你可以用它显示依赖关系 |
| `files` | 全部构建文件，`runs` 表示文件可执行 |
| `lacks` | 构建和运行时需要、但是没有安装，并且不由 `aur` 中的软件包提供的依赖。内容与构建文件中的写法相同，例如 `java-runtime>=17`。如果构建过程需要编译，还可能有 `base-devel`；如果只需要打包，则是 `fakeroot` 和 `binutils` |

### 修改历史

使用 `--history` 时，`aur` 的每一项还包含构建文件的修改历史和 AUR 中的信息，可以在审查时参考：

```json
{
  "history": {
    "count": 42,
    "changes": [{ "id": "e73d0950f8156320996ce22950e9b47a855a5f85", "time": 1766700000, "name": "someone", "mail": "someone@example.org", "subject": "upgpkg: 4.3.2-2" }],
    "recent": "commit e73d0950f8156320996ce22950e9b47a855a5f85\n…",
    "since": { "version": "4.3.1-1", "sure": true, "diff": "diff --git a/.SRCINFO b/.SRCINFO\n…", "cut": false }
  },
  "about": { "Name": "caffeine-ng", "NumVotes": 71, "Maintainer": "someone", "FirstSubmitted": 1395000000 }
}
```

| 字段 | 含义 |
|---|---|
| `count` | 提交总数 |
| `changes` | 全部提交，最新的在前。`time` 是 Unix 时间，单位为秒 |
| `recent` | 最近 3 个提交的说明和改动，最多 48 KiB |
| `since` | 与已安装版本相比的改动，最多 48 KiB，`cut` 表示后面的内容已省略。如果软件包没有安装、没有改动或者无法确定，它就是 `null` |
| `sure` | 历史中有已安装的版本。如果为 `false`，`diff` 就从构建已安装的软件包之前的最后一个提交开始 |
| `about` | 软件包信息，字段由 [AUR 的接口](https://aur.archlinux.org/rpc/swagger)决定。它来自 AUR，如果没有等待 AUR 的回答或者无法连接 AUR，就来自 VAUR，其中还有判定的字段。两者都没有返回时，它就是 `null` |

历史来自 `url` 中的仓库。VAUR 的仓库只包含它收录之后的提交。`plan.json` 不包含这些内容，它们也不影响 `id`。

## 可更新的软件包

```json
{
  "format": 1,
  "vaur": true,
  "updates": [
    { "name": "yay-bin", "old": "13.0.0-1", "new": "13.1.0-1", "moving": false, "ignored": false, "verdict": "safe", "danger": 1, "reason": "" }
  ],
  "missing": ["my-package"],
  "unchecked": [],
  "aur_error": null
}
```

- `vaur` 与安装计划中的含义相同。
- `moving` 为 `true` 时，上游有新的提交，`new` 是构建文件中的版本，可能与 `old` 相同。
- `ignored` 表示软件包在 `pacman.conf` 的 `IgnorePkg` 中，`simaur update` 不会更新它。
- `missing` 是已安装、但是软件库和 AUR 中都没有的软件包。
- `unchecked` 是未能检查是否有新版本的软件包，例如无法连接 AUR 或者 `-git` 软件包的上游。它们不在 `updates` 中。这时退出代码仍然是 0，所以只有 `updates` 和 `unchecked` 都为空时，才能确定没有新版本。
- `aur_error` 说明 AUR 为什么没有返回 `unchecked` 中软件包的信息，格式与[错误](#错误)相同。如果 AUR 正常，只是某些构建文件或者 `-git` 软件包的上游没有返回信息，它就是 `null`。

## 安装和更新的结果

`install` 和 `update` 在结束时输出结果。安装计划、pacman 和 makepkg 的输出都写入标准错误，或者使用 `--quiet` 写入日志。以下是 `simaur install --yes --quiet --json --keep-going fastfetch downgrade no-such-package` 的结果，其中省略了部分依赖：

```json
{
  "format": 1,
  "installed": [
    { "name": "yyjson", "version": "0.13.0-1", "for": "needed" },
    { "name": "fastfetch", "version": "2.73.1-1", "for": "asked" },
    { "name": "downgrade", "version": "12.0.4-1", "for": "asked", "verdict": "safe" }
  ],
  "current": [],
  "unchecked": [],
  "marked": [],
  "removed": [],
  "left": [{ "name": "no-such-package", "error": { "kind": "missing", "names": ["no-such-package"] } }],
  "failed": [],
  "log": "/home/u/.cache/simaur/log/20261230-114141-42.log",
  "error": { "kind": "missing", "names": ["no-such-package"] }
}
```

| 字段 | 含义 |
|---|---|
| `installed` | 已安装或更新的软件包，不包含只用于构建的软件包。`for` 和 `verdict` 与安装计划中的含义相同，来自软件库的软件包没有 `verdict` |
| `current` | 已安装并且无需更新的软件包 |
| `unchecked` | 已安装、但是未能检查是否有新版本的软件包。使用 `install` 时，它们也在 `current` 中 |
| `marked` | 已标记为单独指定安装的软件包。使用 `--asdeps` 时，它是已保留为依赖的软件包 |
| `removed` | 因为冲突而移除的软件包，不包含只用于构建的软件包 |
| `left` | 没有尝试安装的软件包和原因 |
| `failed` | 尝试安装但是没有成功的软件包和原因 |
| `log` | 日志的路径。如果没有使用 `--quiet`，或者日志没有内容，它就是 `null` |
| `error` | 退出代码不是 0 的原因，成功时为 `null` |

如果 simaur 在安装开始之前停止，例如没有得到确认，`installed`、`removed` 和 `failed` 就是空的。

## 构建的结果

`build` 输出以下内容，并把它保存为目录中的 `packages.json`。构建计划和 makepkg 的输出都写入标准错误，或者使用 `--quiet` 写入日志：

```json
{
  "format": 1,
  "lacks": [],
  "packages": [
    {
      "name": "caffeine-ng",
      "version": "4.3.2-2",
      "file": "/home/u/packages/caffeine-ng-4.3.2-2-any.pkg.tar.zst",
      "base": "caffeine-ng",
      "for": "asked",
      "verdict": "safe",
      "size": 149433,
      "sum": "4aa837a283b77bcb940aa8548ba459da306a50bb2117e37d9ea2d02163f87349"
    }
  ],
  "remove": [{ "name": "caffeine", "version": "2.9-1", "by": "caffeine-ng", "automatic": false }],
  "current": [],
  "unchecked": [],
  "left": [],
  "failed": [],
  "log": null,
  "error": null
}
```

| 字段 | 含义 |
|---|---|
| `lacks` | 需要先从软件库安装的依赖，可以直接传给 `pacman -S --needed --asdeps`。内容通常与构建文件中的写法相同，因此 pacman 可以询问由哪个软件包提供。如果你使用了 `--prefer` 并且 pacman 会选择其他软件包，它就是计划选用的软件包 |
| `packages` | 现在需要安装的软件包，请使用一条 `pacman -U` 命令一起安装。已安装的软件包，以及在沙盒中只用于构建的软件包，不在其中。`for` 和 `verdict` 与安装计划中的含义相同，`sum` 是文件的 SHA-256 校验值 |
| `remove` | 安装 `packages` 时，因为冲突而要移除的已安装软件包，与安装计划中的含义相同。这时 pacman 会询问 |
| `current`、`unchecked`、`left` | 与[安装和更新的结果](#安装和更新的结果)中的含义相同 |
| `failed` | 构建失败的软件包和原因 |

如果需要先安装依赖才能继续，退出代码为 17，`error` 的 `kind` 为 `waits`。这时 `lacks` 和 `packages` 中有一个不为空，它包含需要安装的全部内容。如果有软件包构建失败，`packages` 仍然包含其他可以安装的软件包。

## 错误

`plan`、`fetch` 和 `updates` 出错时输出以下内容，退出代码见[命令](command.md#退出代码)。如果命令或选项有误，所有命令都输出这样的内容：

```json
{ "format": 1, "error": { "kind": "missing", "names": ["no-such-package"] } }
```

如果 `plan` 或 `fetch` 使用了 `--keep-going`，并且所有软件包都无法安装，它们就输出安装计划，原因在 `left` 中。

| `kind` | `names` 的内容 | 退出代码 |
|---|---|---|
| `missing` | 不存在的软件包 | 4 |
| `needs` | 找不到的依赖、需要它的软件包 | 6 |
| `cycle` | 构建时互相依赖的软件包 | 6 |
| `arch` | 不支持当前处理器架构的软件包 | 6 |
| `conflict` | 互相冲突的两个软件包 | 6 |
| `breaks` | 安装后依赖会被破坏的已安装软件包 | 6 |
| `removes` | 需要移除其他软件包的软件包、要移除的已安装软件包。只在使用 `--yes` 时出现 | 16 |
| `outdated` | 需要先更新的软件包，可能为空 | 13 |
| `recipe` | 构建文件无效的软件包基础 | 15 |
| `waits` | 需要先安装的依赖或者软件包，只在使用 `build` 时出现 | 17 |
| `offline` | 空 | 7 |
| `server` | 没有返回有效内容的服务器 | 7 |
| `busy` | 因为请求过多而拒绝回答的服务器 | 7 |
| `sandbox` | 空 | 14 |
| `many` | 空。一个安装计划最多包含 200 个 AUR 软件包基础 | 1 |
| `space` | 空 | 11 |
| `stopped` | 空 | 130 |
| `usage` | 错误信息 | 2 |
| `refused` | 空 | 3 |
| `unsafe` | 被 VAUR 判定为不安全的软件包 | 5 |
| `files` | 空。软件包中的文件已存在于系统中 | 6 |
| `build` | 构建失败的软件包基础，后面可能还有相关的软件包。原因在 `why` 中 | 8 |
| `root` | 空 | 9 |
| `locked` | 空 | 10 |
| `changed` | 空 | 12 |
| `lost` | 空。以 root 身份运行的部分意外结束 | 1 |
| `other` | 错误信息 | 1 |

`build` 的 `why` 是以下内容之一：

| `why` | 含义 |
|---|---|
| `sources` | 无法下载源文件 |
| `sums` | 源文件与校验值不符 |
| `signature` | 无法验证源文件的签名 |
| `failed` | 构建失败 |
| `lacks` | 没有生成 `names` 中的第二个软件包 |
| `package` | 生成的软件包无效 |
| `older` | 生成的软件包版本低于已安装的版本，`names` 中的第二项是它的名称 |
| `needs` | 没有构建，因为 `names` 中的第二个软件包基础构建失败 |
