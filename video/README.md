# StaticFlow 视频工作目录

每部作品在 `works/<作品 ID>/` 留一份时间轴、剪辑表和复盘。大文件留在剪辑盘，确定的成片写入 StaticFlow 主内容库。Git 只保存复现流程需要的小文件。

第一部作品是[《三日间的幸福 · 给十年后的我》](works/three-days-of-happiness/README.md)。可以从这份[分章与对白](works/three-days-of-happiness/film.json)和[剪辑表](works/three-days-of-happiness/cuts.csv)开始，也可以直接拿[复盘模板](templates/retrospective.md)开下一部。

| 要做的事 | 工具 |
| --- | --- |
| 规划镜头，核算模型成本，记录接口行为 | [制作手册](production.md) |
| 找断帧、查章节起点、统计每种模型进片的秒数 | [cut_report.py](cut_report.py) |
| 从同一份时间轴生成中文、日语、双语 SRT 和 FFmpeg 章节 | [subtitles.py](subtitles.py) |
| 校验媒体、比对对白、生成封面与章节预览文件 | [prepare.py](prepare.py) |
| 从 LanceDB 重新计算文件哈希，检查网页拖动与搜索 | [verify.py](verify.py) |
| 导出可离线点播的制作实录 | [journal.py](journal.py) |

脚本用 Python 3.10 以上的标准库。`prepare.py` 另需 PATH 中的 ffmpeg 和 ffprobe。下列命令都从仓库根目录运行，脚本本身不上传媒体、不调用生成接口。

## 1　准备一个作品

为每个剪辑版本选一个稳定 ID，用小写英文、数字和单个连字符，最长 96 字节。保留字 `search` 用于接口。把下列文件放进作品目录。

* `film.json` 的 `title`、`synopsis`、`tags`、`published_on` 和版本说明用于网页展示。每一章至少有 `title`、`start_ms`、`summary`。首章在 0 毫秒开始。可选的 `still_ms` 指向章内一帧，否则取章中点。
* `lines` 收录对白。每条写 `start_ms`、`end_ms`、`zh`、`ja`。跨切点时按开口时刻归章。也可在准备时传入每段中文在上、日语在下的双语 SRT，已有记录会逐句比对。
* `cuts.csv` 可选。每行一个剪辑决定。素材入点、出点用毫秒，成片起止用从 0 开始的帧号，区间左闭右开。相同源片始终用同一别名。当前检查针对整数帧率、正常速度、连续硬切的时间线。
* `README.md` 记录取舍、踩坑和可复用方法。完成后把作品链接加到本页。

```bash
WORK=video/works/three-days-of-happiness
STAGE="$(mktemp -d)"
python3 -B video/cut_report.py "$WORK/cuts.csv" --fps 24
python3 -B video/subtitles.py "$WORK/film.json" --duration-ms 270000 --out "$STAGE/tracks"
```

## 2　只在临时目录准备发行包

下面是这次的实际命名。新作品替换文件路径。如果没有 MOV，删掉 `--mov` 和 JSON 的 `archive_label`。没有无字幕底片时省略 `--stills-from`，脚本会从播放版截取缩略图。

```bash
CUT="$HOME/Movies/フローイング/三日间的幸福/全动画预告 02"
MEDIA="$CUT/中日双语"
NAME='三日间的幸福 · 给十年后的我'
MP4="$MEDIA/$NAME（双语歌词与对白）.mp4"
MOV="$MEDIA/$NAME（双语对白）.mov"
POSTER="$MEDIA/同人动画预告 · 绘制海报/绿草地/B站-绿草地-16x9.jpg"
python3 -B video/prepare.py "$WORK/film.json" \
  --mp4 "$MP4" --mov "$MOV" --poster "$POSTER" \
  --stills-from "$CUT/$NAME.mp4" --srt "$MEDIA/原版外挂字幕/对白 · 中日双语.srt" \
  --decode --out "$STAGE/release"
```

`--decode` 会把两版的画面和每条音轨完整解码一次。脚本打印实际字节数、SHA-256 和导入命令，输出目录里只有 `manifest.json`、`poster.jpg` 和一张四列的 `storyboard.jpg`。先看分镜表，有重复、闭眼或字幕遮脸就改 `still_ms`，再输出到新目录。

## 3　先试写，再读回

按[开发规程](../docs/development.md)检查空间和编译器，串行构建最新 CLI。Mac 使用 PATH 里的 huacnlee/cargo。先在一份新的临时内容库里演练。

```bash
scripts/build_host.sh cli --release
SF_CLI="$PWD/target/release-backend/sf-cli"
CONTENT_DB="$STAGE/lancedb"
mkdir "$CONTENT_DB"
"$SF_CLI" video --db-path "$CONTENT_DB" import \
  --manifest "$STAGE/release/manifest.json" --file "$MP4" --archive "$MOV" \
  --poster "$STAGE/release/poster.jpg" --storyboard "$STAGE/release/storyboard.jpg"
python3 -B video/verify.py "$STAGE/release/manifest.json" --cli "$SF_CLI" --db "$CONTENT_DB"
"$SF_CLI" video --db-path "$CONTENT_DB" search --query '青梅竹马' --mode hybrid
```

正式写入前按[存储说明](../docs/operations.md)确认内容库的当前代次、表结构和备份。把 `CONTENT_DB` 指向该路径后，重跑导入和读回。已有库不要重新初始化。若设置了独立预览服务，还能对同一份数据做全流校验。

```bash
python3 -B video/verify.py "$STAGE/release/manifest.json" \
  --cli "$SF_CLI" --db "$CONTENT_DB" --api "$PREVIEW_ORIGIN/api" --full
```

这次 Mac 上的系统代理会接管发往本机的请求，造成浏览器能播、脚本却报连接提前关闭。校验脚本访问 `127.0.0.1`、`localhost` 和 `::1` 的预览服务时会直接连接，其他主机沿用系统设置。

## 4　出现中断时

* 同一内容库一次只允许一个视频导入进程。CLI 通过文件锁互斥，进程退出会释放锁。保留锁文件即可。
* 两版视频按完整 SHA-256 去重，逐个导入，每个文件上限 1 GiB。每张 JPEG 上限 4 MiB，影片最多 256 章。向量由本机中文模型生成。先确认机器上的模型缓存可用。
* 在 `video_assets` 核对实际内容，在 `video_segments` 核对分章和向量，最后才向 `videos` 写入可见条目。三张表各自提交。失败时可能留下尚未发布的素材或分章。
* 首先运行 `sf-cli video --db-path "$CONTENT_DB" verify --id <作品ID>`。确认未发布且输入没有改变后，再重试原命令。相同版本会读回校验，新剪辑须换 ID。内容冲突、存储错误或发现重复行时，停止写入并检查数据，保留源文件。

[网页接口](../crates/backend/API.md#视频与章节检索)使用 `/api/videos`。网页入口为 `/media/video`。播放链接里的 `t` 是秒，检索结果的 `at_ms` 是毫秒。导入、构建预览和切换线上服务是三个独立步骤。

## 制作实录

在 `works/<id>/production.html` 写一篇经过审阅的 HTML 正文，参考[首篇](works/three-days-of-happiness/production.html)。这份正文与 `cuts.csv` 同时供应博客页与离线版。可直接用 HTML 的 figure、picture、audio、video、details 和 table。媒体要有替代文字、说明和可访问的控件。不要把远程网页、聊天记录或生成工具返回的 HTML 直接当成模板。

* 文章根节点用 `<article class="journal" data-fps="24">`，帧率要与剪辑表一致。使用 `data-cover` 标记封面图片。
* 按钮上的 `data-clip="29 43"` 表示播放成片第 29 到 43 秒。用 `data-title` 指定弹窗名称。用 `data-still="4"` 引用第 4 章的缩略图，章节从 1 开始。
* `data-edit-chart` 放置逐段时间线。逐章记录用 `details[data-scene]`，里面放 `button[data-watch]`。网站从同一份发行清单生成中日对白和回放入口。剪辑表使用 [cut_report.py](cut_report.py) 要求的列顺序，不要在别名中加逗号。
* 站内版本需要在 [journal.rs](../crates/frontend/src/pages/video/journal.rs) 登记已审核的作品 ID、正文和剪辑表。登记后列表和详情页自动显示「制作实录」。用 `picks` 指定首页精选片段，填写 1 到 5 个从 1 开始的章节号。最新作品会展示对应的剧照、时间和标题，留空数组即可关闭。正文随前端编译，LanceDB 只提供媒体和结构化时间轴。增加文章需重新构建前端。
* 本机版本用 [journal.py](journal.py) 把同一套样式、脚本、海报、缩略图和清单写进单个 HTML。它只引用旁边的 MP4。下面接着第 2 步的变量执行，输出文件需为新路径。

```bash
python3 -B video/journal.py "$WORK" "$STAGE/release" "$MP4" \
  --out "$MEDIA/三日间的幸福 · 制作实录.html"
```

如果需要拷贝给另一台机器，带上 HTML 和同名 MP4。文件名含日文、空格与中文标点也无需重命名。先浏览开篇，再分别点一章、一句对白和一个剪辑段，核对起止位置。
