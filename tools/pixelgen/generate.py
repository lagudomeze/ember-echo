#!/usr/bin/env python3
"""P5 素材生成器：把 `jobs/*.json` 的提示词提交给本机 ComfyUI，并记录 seed/耗时/显存。

只依赖标准库（urllib / subprocess），生成结果原样保存，像素规格由
`postprocess.py` 收口（画布、站立高度、色板、描边）。

用法（在 GPU 机仓库根目录）::

    python tools/pixelgen/generate.py --jobs tools/pixelgen/jobs/p5_batch.json --out out/p5
    python tools/pixelgen/generate.py --jobs ... --out out/p5 --dry-run   # 只打印工作流

每个任务写 `out/<批次>/<name>/record.json`：seed、prompt、参数、开始/结束时间、
耗时、显存峰值与 ComfyUI prompt_id。复现记录汇总见
`docs/design/P5-素材管线复现记录.md`。
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

POLL_SECONDS = 2.0
TIMEOUT_SECONDS = 900


def now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def http_json(url: str, payload: dict | None = None, timeout: float = 30.0) -> dict:
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    request = urllib.request.Request(
        url,
        data=data,
        headers={"Content-Type": "application/json"},
        method="POST" if payload is not None else "GET",
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return json.loads(response.read().decode("utf-8"))


def vram_used_mb() -> int | None:
    """当前显存占用（MiB）；没有 nvidia-smi 时返回 None。"""
    try:
        result = subprocess.run(
            ["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"],
            capture_output=True,
            check=True,
            text=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    try:
        return max(int(line.strip()) for line in result.stdout.splitlines() if line.strip())
    except ValueError:
        return None


def build_workflow(job: dict, comfy: dict) -> dict:
    """按 美术资产-v1 §6.5 的节点链拼 API 工作流。"""
    seed = int(job["seed"])
    workflow: dict[str, dict] = {
        "1": {
            "class_type": "UnetLoaderGGUF",
            "inputs": {"unet_name": comfy["unet"]},
        },
        "2": {
            "class_type": "CLIPLoader",
            "inputs": {"clip_name": comfy["clip"], "type": "qwen_image"},
        },
        "3": {
            "class_type": "CLIPTextEncode",
            "inputs": {"clip": ["2", 0], "text": job["prompt"]},
        },
        "4": {
            "class_type": "CLIPTextEncode",
            "inputs": {"clip": ["2", 0], "text": job.get("negative", "")},
        },
        "5": {
            "class_type": "VAELoader",
            "inputs": {"vae_name": comfy["vae"]},
        },
        "6": {
            "class_type": "EmptySD3LatentImage",
            "inputs": {
                "width": int(comfy["width"]),
                "height": int(comfy["height"]),
                "batch_size": 1,
            },
        },
        "7": {
            "class_type": "ModelSamplingAuraFlow",
            "inputs": {"model": ["1", 0], "shift": float(comfy["shift"])},
        },
        "8": {
            "class_type": "KSampler",
            "inputs": {
                "model": ["7", 0],
                "positive": ["3", 0],
                "negative": ["4", 0],
                "latent_image": ["6", 0],
                "seed": seed,
                "steps": int(comfy["steps"]),
                "cfg": float(comfy["cfg"]),
                "sampler_name": comfy["sampler"],
                "scheduler": comfy["scheduler"],
                "denoise": 1.0,
            },
        },
        "9": {
            "class_type": "VAEDecode",
            "inputs": {"samples": ["8", 0], "vae": ["5", 0]},
        },
    }
    image = ["9", 0]
    if job.get("debackground", True):
        # 去背模型由任务显式给出，缺省 u2net（美术规格 v2 §1；禁止 RMBG-2.0）。
        workflow["10"] = {
            "class_type": "EmberRemoveBackground",
            "inputs": {
                "image": image,
                "model": job.get("debackground_model", "u2net"),
            },
        }
        image = ["10", 0]
    workflow["11"] = {
        "class_type": "SaveImage",
        "inputs": {"images": image, "filename_prefix": job["name"]},
    }
    return workflow


def first_image(history_entry: dict) -> tuple[str, str, str]:
    for node in history_entry.get("outputs", {}).values():
        for image in node.get("images", []):
            return image["filename"], image.get("subfolder", ""), image.get("type", "output")
    raise RuntimeError("ComfyUI 没有返回图片")


def run_job(job: dict, comfy: dict, out_root: Path, dry_run: bool) -> dict:
    workflow = build_workflow(job, comfy)
    if dry_run:
        print(f"[dry-run] {job['name']} seed={job['seed']}")
        print(json.dumps(workflow, ensure_ascii=False, indent=2))
        return {}

    base = comfy["base_url"].rstrip("/")
    started = now()
    clock = time.monotonic()
    vram_before = vram_used_mb()
    submitted = http_json(f"{base}/prompt", {"prompt": workflow})
    prompt_id = submitted["prompt_id"]
    print(f"[generate] {job['name']} 已提交 prompt_id={prompt_id}")

    vram_peak = vram_before
    while True:
        if time.monotonic() - clock > TIMEOUT_SECONDS:
            raise TimeoutError(f"{job['name']} 超过 {TIMEOUT_SECONDS}s 未完成")
        history = http_json(f"{base}/history/{prompt_id}")
        entry = history.get(prompt_id)
        if entry and entry.get("status", {}).get("completed"):
            break
        current = vram_used_mb()
        if current is not None:
            vram_peak = current if vram_peak is None else max(vram_peak, current)
        time.sleep(POLL_SECONDS)

    seconds = round(time.monotonic() - clock, 1)
    filename, subfolder, kind = first_image(entry)

    job_dir = out_root / job["name"]
    job_dir.mkdir(parents=True, exist_ok=True)
    query = urllib.parse.urlencode(
        {"filename": filename, "subfolder": subfolder, "type": kind}
    )
    png_path = job_dir / "generated.png"
    with urllib.request.urlopen(f"{base}/view?{query}", timeout=120) as response:
        png_path.write_bytes(response.read())

    record = {
        "name": job["name"],
        "kind": job["kind"],
        "seed": job["seed"],
        "prompt": job["prompt"],
        "negative": job.get("negative", ""),
        "comfy": {key: comfy[key] for key in ("width", "height", "steps", "cfg", "sampler", "scheduler", "shift")},
        "debackground": job.get("debackground", True),
        "comfy_prompt_id": prompt_id,
        "started_at": started,
        "finished_at": now(),
        "seconds": seconds,
        "vram_peak_mb": vram_peak,
        "generated_png": str(png_path.relative_to(out_root)),
    }
    (job_dir / "record.json").write_text(
        json.dumps(record, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"[generate] {job['name']} 完成：{seconds}s，显存峰值 {vram_peak} MiB -> {png_path}")
    return record


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="生成 P5 批次素材")
    parser.add_argument("--jobs", required=True, type=Path, help="任务 JSON")
    parser.add_argument("--out", required=True, type=Path, help="输出根目录")
    parser.add_argument("--dry-run", action="store_true", help="只打印工作流，不提交")
    args = parser.parse_args(argv)

    batch = json.loads(args.jobs.read_text(encoding="utf-8"))
    comfy = batch["comfy"]
    records = []
    for job in batch["jobs"]:
        records.append(run_job(job, comfy, args.out, args.dry_run))
    if not args.dry_run:
        args.out.mkdir(parents=True, exist_ok=True)
        (args.out / "batch_record.json").write_text(
            json.dumps(records, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
