"""Draws screenshots with known text for tests/rust/benchmark.rs.

pip install playwright
python tests/benchmark/generate.py OUTPUT_FOLDER --seed 1 [--count 8] [--text fresh|practice] [--browser chrome|msedge]

Draws with the installed Chrome or Edge. The same seed gives the same pictures on one machine.
"""
import argparse, html, pathlib, random
from playwright.sync_api import sync_playwright

ZH = """今天下午的会议改到三点半，请大家提前十分钟到场。|这批货预计周五送到仓库，到货后请先核对数量再签字。|如果页面一直打不开，可以先清理缓存，然后重新登录。|山脚下的小镇很安静，傍晚能听见远处的钟声。|新版本修复了导出失败的问题，同时缩短了启动时间。|他把旧相机擦干净，小心地放回了木盒子里。|报名截止日期是本月底，逾期将无法参加抽签。|雨停以后，街道上飘着桂花的香气。|请不要把密码告诉任何人，包括自称客服的人员。|这道菜的关键在于火候，水开之后要立刻转小火。|实验结果与预期基本一致，误差控制在百分之二以内。|列车晚点约二十分钟，请旅客在候车室耐心等待。|孩子们在操场上放风筝，笑声传得很远。|合同一式两份，双方各执一份，签字后生效。|冬天的湖面结了厚厚的冰，阳光照上去闪闪发亮。|如需退款，请在订单详情页提交申请并上传凭证。|图书馆周一闭馆，其他时间早上九点开放。|这条路正在施工，建议从东侧的辅路绕行。|她每天坚持写日记，已经整整写了十年。|电池电量低于百分之十时，系统会自动降低亮度。|老人坐在门口的藤椅上，慢慢地讲着从前的故事。|请将附件转换为图片格式后再上传，大小不超过五兆。|航班因天气原因取消，乘客可以免费改签一次。|秋天的山林层层叠叠，红的黄的绿的混在一起。""".split("|")
EN = """The meeting has been moved to the second floor.|Please check the number of boxes before you sign the form.|A light rain fell over the harbor for most of the night.|You can export the report as a spreadsheet or a text file.|The old bridge was closed for repairs until the end of June.|Her letters were kept in a small wooden box under the stairs.|If the page does not load, clear the cache and sign in again.|The committee will publish its final decision next Thursday.|Fresh bread and strong coffee were waiting on the table.|This update reduces memory use and fixes several crashes.|Never share your password with anyone who calls you.|The train to the coast leaves every morning at half past seven.|Most of the visitors arrived by boat and stayed for a week.|Turn the heat down as soon as the water begins to boil.|Results may vary depending on the size of the sample.|He read the same page twice and still did not understand it.|Refunds are processed within five working days.|The garden behind the museum is open to everyone.|Keep the receipt in case you need to return the product.|Snow covered the valley and the road disappeared completely.|Your changes will be saved when you close the window.|The library offers free lessons on Saturday afternoons.|They walked along the river until the lights came on.|Battery life depends on brightness and network conditions.""".split("|")
TITLE_ZH = "本周工作安排|用户使用指南|旅行笔记|常见问题解答|项目进度说明|秋季活动通知|读书摘录|设备维护记录".split("|")
TITLE_EN = "Weekly Schedule|Getting Started|Travel Notes|Frequently Asked Questions|Project Status|Season Opening|Reading List|Maintenance Log".split("|")
UI_ZH = "自动保存|显示通知|夜间模式|同步联系人|后台下载|位置权限|开机启动|隐藏侧边栏|语言与地区|清除缓存|导出数据|账号安全|默认浏览器|字体大小|检查更新|使用流量提醒".split("|")
UI_EN = "Auto save|Show notifications|Night mode|Sync contacts|Background download|Location access|Hide sidebar|Language and region|Clear cache|Export data|Account security|Default browser|Text size|Data usage alert".split("|")
STATE_ZH, STATE_EN = "已开启|已关闭|跟随系统|仅无线网络|每天一次".split("|"), "Enabled|Disabled|Use system setting|Wireless only|Once a day".split("|")
NOUN_ZH = "陶瓷水杯|纯棉毛巾|折叠雨伞|蓝牙音箱|竹制砧板|登山背包|护眼台灯|保温饭盒|无线鼠标|瑜伽垫|收纳箱|电动牙刷".split("|")
NOUN_EN = "Ceramic mug|Cotton towel|Folding umbrella|Speaker|Bamboo board|Hiking backpack|Reading lamp|Lunch box|Wireless mouse|Yoga mat|Storage box|Toothbrush".split("|")
CITY_ZH, CITY_EN = "杭州|成都|青岛|西安|厦门|长沙|昆明|沈阳".split("|"), "Boston|Denver|Seattle|Austin|Portland|Chicago|Dallas|Miami".split("|")
# The recognition code was adjusted with the texts above. The published results use these.
FRESH = dict(
    ZH="""搬家那天下着小雪，邻居们都过来帮忙抬箱子。|请在付款前仔细核对收件人姓名与详细地址。|博物馆新展出的青铜器吸引了许多年轻观众。|软件更新期间请勿关闭电源，否则可能损坏数据。|外婆做的红烧鱼，总要放一小勺自家酿的米酒。|本次培训共分三个阶段，每个阶段结束后都有测验。|登山途中突然起雾，领队决定原地休息半小时。|如发现漏水现象，请立即关闭总阀并联系物业。|他用攒了半年的零花钱，买下了那把旧吉他。|这份报告引用的数据来自去年第四季度的调查。|傍晚的渔港很热闹，刚靠岸的船正忙着卸货。|密码长度至少八位，且必须同时包含字母和数字。|裁判吹响哨声的那一刻，全场观众都站了起来。|药品应存放在阴凉干燥处，避免儿童接触。|编辑部欢迎读者来信，优秀稿件将刊登在下期。|由于道路结冰，早班公交车暂停运营两小时。|窗台上的薄荷长得很快，隔几天就要剪一次。|申请人须携带身份证原件及两张近期照片。|模型训练耗费了大量时间，最终效果却并不理想。|灯塔的光每隔八秒扫过海面，为夜航的船指路。|这台洗衣机噪音偏大，建议垫一块橡胶减震垫。|辩论赛决赛将于下周六在学校礼堂举行。|他翻遍抽屉，终于找到那枚生锈的钥匙。|若对评审结果有异议，可在七日内提出复核。""",
    EN="""Our flight was delayed because of heavy fog at the airport.|Enter the code we sent to your phone to continue.|The bakery on the corner opens before sunrise every day.|Make sure the power cable is firmly connected to the socket.|Several paintings from the private collection will be sold in June.|My grandfather taught me how to repair clocks and radios.|Drag the file into this window to start the upload.|The survey covers more than forty villages in the northern hills.|Wash the vegetables twice and drain them well before cooking.|An unexpected error occurred while opening the database.|The jury could not agree and asked the judge for advice.|Wild geese crossed the quiet lake just after midnight.|Members receive a discount of fifteen percent on all orders.|Keep this product away from heat, sparks and open flames.|She quickly wrapped the vase in thick paper and tape.|The new subway line will connect the campus with the stadium.|Our office is closed on public holidays and every Sunday.|He fixed the zipper with a pair of pliers and some wax.|Unsaved work may be lost if you restart the computer now.|The orchestra played two encores to an enthusiastic crowd.|Water the plants less often during the winter months.|A small donation helps us keep this project alive.|The witness described a blue van with a broken headlight.|Choose a quiet room and speak clearly into the microphone.""",
    TITLE_ZH="搬迁注意事项|会员服务条款|周末徒步路线|故障排查手册|季度销售分析|社区公告栏|阳台种菜心得|招聘岗位说明",
    TITLE_EN="Moving Checklist|Terms of Service|Weekend Hikes|Repair Manual|Quarterly Report|Community Board|Balcony Garden|Open Positions",
    UI_ZH="蓝牙设备|屏幕亮度|勿扰模式|自动锁屏|云端备份|麦克风权限|桌面壁纸|键盘声音|家长控制|省电模式|存储空间|热点共享|指纹解锁|来电铃声|安装来源|无障碍功能",
    UI_EN="Bluetooth devices|Screen brightness|Quiet hours|Auto lock|Cloud backup|Microphone access|Wallpaper|Keyboard sounds|Parental controls|Battery saver|Storage|Personal hotspot|Fingerprint unlock|Ringtone",
    STATE_ZH="允许|禁止|询问我|充电时|从不",
    STATE_EN="Allow|Never|Ask me first|While charging|On weekdays",
    NOUN_ZH="不锈钢炒锅|羊毛围巾|儿童积木|机械键盘|玻璃花瓶|露营帐篷|空气加湿器|真皮钱包|跳绳|硅胶刮刀|挂钟|遮光窗帘",
    NOUN_EN="Frying pan|Wool scarf|Building blocks|Keyboard|Glass vase|Camping tent|Humidifier|Leather wallet|Jump rope|Rubber spatula|Wall clock|Window curtain",
    CITY_ZH="广州|南京|武汉|重庆|哈尔滨|福州|贵阳|兰州",
    CITY_EN="Houston|Phoenix|Atlanta|Detroit|Orlando|Memphis|Tucson|Oakland",
)
FONT_ZH = ["Microsoft YaHei", "SimSun", "DengXian", "SimHei"]
FONT_EN = ["Segoe UI", "Arial", "Georgia", "Verdana", "Times New Roman", "Calibri"]


class Page:
    def __init__(self, r, kind):
        self.r, self.kind, self.text, self.cells = r, kind, [], None
        self.width, self.height, self.scale = 760, 520, r.choice([1, 1.25, 1.5, 2])

    def say(self, text):
        self.text.append(text)
        return html.escape(text)

    def paragraphs(self, pool, count, size, join=""):
        out = []
        for _ in range(count):
            text = join.join(self.r.sample(pool, self.r.randint(2, 4)))
            out.append(f'<p style="margin:0 0 {size * .8}px">{self.say(text)}</p>')
        return "".join(out)


def article(r, kind):
    p, zh = Page(r, kind), kind == "zh"
    size = r.choice([14, 15, 16, 18]); font = r.choice(FONT_ZH if zh else FONT_EN)
    ink, paper = r.choice([("#222", "#fff"), ("#333", "#f7f7f7"), ("#1f2d3d", "#eef3f8"), ("#3b3228", "#f6efe0")])
    body = f'<h1 style="font-size:{size * 1.7}px;margin:0 0 {size}px">{p.say(r.choice(TITLE_ZH if zh else TITLE_EN))}</h1>'
    body += p.paragraphs(ZH if zh else EN, 4, size, "" if zh else " ")
    return p, f"font:{size}px/1.65 '{font}';color:{ink};background:{paper};padding:28px 36px", body


def small(r, kind):
    p = Page(r, kind); p.scale = 1; p.width, p.height = 620, 330
    return p, "font:12px/1.6 'Microsoft YaHei';color:#444;background:#fff;padding:18px 22px", p.paragraphs(ZH, 3, 12) + p.paragraphs(EN, 2, 12, " ")


def mixed(r, kind):
    p = Page(r, kind); size = r.choice([14, 15, 16]); rows = []
    for _ in range(9):
        order = f"{r.choice('ABKQTX')}{r.randint(10000, 99999)}-{r.randint(100, 999)}"
        rows.append(r.choice([
            f"订单 {order} 已发货，共 {r.randint(2, 60)} 件，金额 {r.randint(10, 9999)}.{r.randint(10, 99)} 元",
            f"版本 {r.randint(1, 9)}.{r.randint(0, 20)}.{r.randint(0, 9)} 发布于 202{r.randint(1, 9)}-{r.randint(1, 12):02d}-{r.randint(1, 28):02d}",
            f"服务器 192.168.{r.randint(2, 99)}.{r.randint(2, 250)} 端口 {r.randint(1000, 9999)} 响应 {r.randint(12, 880)} ms",
            f"请访问 www.example{r.randint(20, 99)}.com/help 查看 Windows 安装说明",
            f"联系人 {r.choice(['Tom', 'Anna', 'David', 'Susan'])}，电话 0{r.randint(20, 99)}-{r.randint(2000, 8999)}{r.randint(1000, 9999)}",
            f"CPU 占用 {r.randint(2, 99)}%，内存 {r.randint(2, 64)} GB，温度 {r.randint(35, 88)} 度"]))
    return p, f"font:{size}px 'Microsoft YaHei';color:#222;background:#fff;padding:26px 32px", "".join(f'<div style="margin-bottom:{size * 1.3}px">{p.say(t)}</div>' for t in rows)


def dark(r, kind):
    p, zh = Page(r, kind), r.random() < .5; size = r.choice([14, 15, 16]); rows = ""
    back, card, ink = r.choice([("#1b1d21", "#26292f", "#e3e6eb"), ("#0d1530", "#17224a", "#dfe7ff"), ("#202020", "#2d2d2d", "#f0f0f0")])
    for name in r.sample(UI_ZH if zh else UI_EN, 8):
        rows += f'<div style="display:flex;justify-content:space-between;background:{card};border-radius:8px;padding:12px 18px;margin-bottom:9px"><span>{p.say(name)}</span><span style="opacity:.75">{p.say(r.choice(STATE_ZH if zh else STATE_EN))}</span></div>'
    return p, f"font:{size}px '{'Microsoft YaHei' if zh else 'Segoe UI'}';color:{ink};background:{back};padding:24px 30px", rows


def table(r, kind):
    p, zh = Page(r, kind), r.random() < .5; count = r.randint(5, 9); size = r.choice([14, 15, 16])
    names, cities = (NOUN_ZH, CITY_ZH) if zh else (NOUN_EN, CITY_EN)
    head = ["商品", "单价", "库存", "发货地", "日期"] if zh else ["Product", "Price", "Stock", "Ships from", "Date"]
    rows = [head] + [[n, f"{r.randint(5, 999)}.{r.randint(10, 99)}", str(r.randint(10, 9999)), r.choice(cities) if r.random() > .15 else "", f"2026-{r.randint(1, 12):02d}-{r.randint(1, 28):02d}"] for n in r.sample(names, count)]
    p.cells = rows; style = r.choice(["grid", "lines", "plain"]); line = "1px solid #a9b2c0"
    border = {"grid": f"border:{line}", "lines": f"border-bottom:{line}", "plain": ""}[style]
    body = f'<table style="border-collapse:collapse;width:100%">' + "".join("<tr>" + "".join(f'<{"th" if i == 0 else "td"} style="{border};padding:{r.choice([9])}px 14px;text-align:left">{html.escape(c)}</td>' for c in row) + "</tr>" for i, row in enumerate(rows)) + "</table>"
    p.text = [c for row in rows for c in row if c]
    return p, f"font:{size}px '{r.choice(FONT_ZH[:1] if zh else FONT_EN[:3])}';color:#222;background:#fff;padding:22px 26px", body


def photo(r, kind):
    """A page seen at an angle under uneven light. A stand-in for photos, not a real one."""
    p, zh = Page(r, kind), r.random() < .5; p.scale = r.choice([1.5, 2])
    body = p.paragraphs(ZH if zh else EN, 3, 18, "" if zh else " ")
    turn = r.uniform(-6, 6); tilt = r.uniform(-14, 14); light = r.choice(["left", "right", "top left", "bottom right"])
    page = f"<div style=\"position:absolute;inset:44px 56px;padding:26px 34px;background:linear-gradient(to {light},#d9cfb8,#f2ead8);font:18px/1.7 '{'SimSun' if zh else 'Georgia'}';color:#2d2923;transform:perspective(1400px) rotateY({tilt:.2f}deg) rotate({turn:.2f}deg);filter:blur(.35px)\">{body}</div>"
    return p, "background:#5b544b;position:relative", page


KINDS = {"zh": article, "en": article, "mixed": mixed, "small": small, "dark": dark, "table": table, "photo": photo}


def main():
    ap = argparse.ArgumentParser(); ap.add_argument("output"); ap.add_argument("--seed", type=int, required=True)
    ap.add_argument("--count", type=int, default=8); ap.add_argument("--browser", default="chrome")
    ap.add_argument("--text", choices=["fresh", "practice"], default="fresh"); a = ap.parse_args()
    if a.text == "fresh": globals().update({name: words.split("|") for name, words in FRESH.items()})
    out = pathlib.Path(a.output).resolve(); out.mkdir(parents=True, exist_ok=True); truth = {}
    with sync_playwright() as play:
        browser = play.chromium.launch(channel=a.browser)
        for kind, make in KINDS.items():
            for i in range(a.count):
                p, style, body = make(random.Random(f"{a.seed}-{kind}-{i}"), kind); name = f"{kind}-{i:02d}"
                truth[name] = {"kind": kind, "text": p.text, "cells": p.cells}
                tab = browser.new_page(viewport={"width": p.width, "height": p.height}, device_scale_factor=p.scale)
                tab.set_content(f'<!doctype html><meta charset="utf-8"><style>*{{box-sizing:border-box}}html,body{{margin:0;height:100%;overflow:hidden}}</style><body style="{style}">{body}</body>')
                tab.screenshot(path=out / f"{name}.png")
                # The same picture without its text shows what a perfect removal would leave.
                tab.add_style_tag(content="*{color:transparent!important}")
                tab.screenshot(path=out / f"{name}.clean.png"); tab.close()
        browser.close()
    # One line per value: name, kind, then the paragraphs or the table rows.
    lines = []
    for name, t in truth.items():
        lines.append("\t".join(["#", name, t["kind"], str(len(t["cells"][0]) if t["cells"] else 0)]))
        lines += ["\t".join(row) for row in t["cells"]] if t["cells"] else t["text"]
    (out / "truth.txt").write_text("\n".join(lines) + "\n", encoding="utf8")
    print(f"{len(truth)} pictures in {out}")


if __name__ == "__main__": main()
