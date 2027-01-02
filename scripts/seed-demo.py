#!/usr/bin/env python3
"""一键环境种子题库：通过真实 API 写入示例知识点与题目。

不手写内容寻址哈希——所有 blob 哈希由服务端 Canonical JSON + SHA-256 生成。
用法：python scripts/seed-demo.py [base_url] [username] [password]
默认：http://127.0.0.1:8088  teacher / teacher123
"""

import json
import sys
import urllib.error
import urllib.request

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8088"
USERNAME = sys.argv[2] if len(sys.argv) > 2 else "teacher"
PASSWORD = sys.argv[3] if len(sys.argv) > 3 else "teacher123"
SCHOOL = "school-1"
REPO = "demo-math"


def call(method, path, body=None, token=None):
    data = json.dumps(body, ensure_ascii=False).encode("utf-8") if body is not None else None
    req = urllib.request.Request(BASE + path, data=data, method=method)
    if token:
        req.add_header("Authorization", "Bearer " + token)
    if body is not None:
        req.add_header("content-type", "application/json")
    try:
        with urllib.request.urlopen(req) as resp:
            return json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        raise RuntimeError(f"{method} {path} -> {e.code}: {e.read().decode('utf-8')}") from e


KNOWLEDGE_NODES = [
    ("k-math", None, "数学", "数学", 1),
    ("k-eq", "k-math", "一元二次方程", "数学/一元二次方程", 1),
    ("k-fn", "k-math", "函数与图像", "数学/函数与图像", 2),
    ("k-geo", "k-math", "相似三角形", "数学/相似三角形", 3),
    ("k-prob", "k-math", "概率统计", "数学/概率统计", 4),
]

ITEMS = [
    {
        "stem": r"方程 $x^2-5x+6=0$ 的两根之和为（　）",
        "answer": "A", "analysis": r"由韦达定理 $x_1+x_2=5$。",
        "options": [{"id": "A", "text": "5"}, {"id": "B", "text": "-5"}, {"id": "C", "text": "6"}, {"id": "D", "text": "-6"}],
        "knowledgePoints": ["数学/一元二次方程"], "difficulty": "easy", "itemType": "choice", "score": 3,
    },
    {
        "stem": r"若关于 $x$ 的方程 $x^2+mx+1=0$ 有两个相等实根，则 $m=$ ____。",
        "answer": r"$m=\pm 2$", "analysis": r"判别式 $\Delta=m^2-4=0$。",
        "options": [],
        "knowledgePoints": ["数学/一元二次方程"], "difficulty": "medium", "itemType": "fill", "score": 4,
    },
    {
        "stem": r"已知二次函数 $y=x^2-2x-3$，求其顶点坐标。",
        "answer": r"$(1,-4)$", "analysis": r"配方 $y=(x-1)^2-4$。",
        "options": [],
        "knowledgePoints": ["数学/函数与图像"], "difficulty": "hard", "itemType": "essay", "score": 10,
    },
    {
        "stem": r"两个相似三角形对应边之比为 $2:3$，则面积之比为（　）",
        "answer": "B", "analysis": "面积比等于相似比的平方。",
        "options": [{"id": "A", "text": "2:3"}, {"id": "B", "text": "4:9"}, {"id": "C", "text": "3:2"}, {"id": "D", "text": "9:4"}],
        "knowledgePoints": ["数学/相似三角形"], "difficulty": "easy", "itemType": "choice", "score": 3,
    },
    {
        "stem": "某班 40 名同学一次数学测验的平均分为 82 分，其中 24 名男生平均 80 分，求女生平均分。",
        "answer": "85", "analysis": "总分 3280，男生 1920，女生 1360/16=85。",
        "options": [],
        "knowledgePoints": ["数学/概率统计"], "difficulty": "medium", "itemType": "short_answer", "score": 6,
    },
    {
        "stem": r"不等式 $2x-4>0$ 的解集是（　）",
        "answer": "A", "analysis": r"移项得 $2x>4$，故 $x>2$。",
        "options": [{"id": "A", "text": r"$x>2$"}, {"id": "B", "text": r"$x<2$"}, {"id": "C", "text": r"$x>-2$"}, {"id": "D", "text": r"$x<-2$"}],
        "knowledgePoints": ["数学/一元二次方程"], "difficulty": "easy", "itemType": "choice", "score": 3,
    },
]


def main():
    token = call("POST", "/api/id/token", {
        "username": USERNAME, "password": PASSWORD, "audience": "sharing",
    })["accessToken"]
    actor = call("GET", "/api/id/userinfo", token=token)
    school = actor["scope"]["schoolId"]
    print("logged in:", actor["id"], "school:", school)

    call("POST", "/api/repos", {
        "schoolId": school, "repoId": REPO, "name": "示例初中数学题库", "defaultBranch": "main",
    }, token)
    print("repo ready:", REPO)

    for node_id, parent_id, label, path, order in KNOWLEDGE_NODES:
        call("POST", "/api/knowledge/tree", {
            "schoolId": school, "nodeId": node_id, "parentId": parent_id,
            "label": label, "path": path, "sortOrder": order,
        }, token)
    print("knowledge nodes:", len(KNOWLEDGE_NODES))

    r = call("POST", f"/api/repos/{REPO}/items/import", {
        "schoolId": school, "branch": "main",
        "items": [{"content": item} for item in ITEMS],
    }, token)
    print("imported items:", r["imported"], "commit:", r["commitHash"][:12])

    cand = call("GET", f"/api/repos/{REPO}/candidates?schoolId={school}&refName=main", token=token)
    print("candidate pool:", cand["total"], cand["byKnowledge"])
    print("SEED OK")


if __name__ == "__main__":
    main()
