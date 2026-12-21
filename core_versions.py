"""Manual, single-source Git maintenance. No dependencies beyond Python and Git."""
import json, sys
import os
from pathlib import Path
import subprocess
import time

ROOT = Path.cwd().resolve()
URL = 'https://github.com/LALALALAFFF/AzurPilot.git'
BRANCH = 'master'
CANDIDATE = 'refs/azurpilot/candidate'
HISTORY = 'refs/azurpilot/history/'


def git(*args):
    env = dict(os.environ, GIT_TERMINAL_PROMPT='0', GIT_ALLOW_PROTOCOL='https',
               GIT_NO_LAZY_FETCH='1', GIT_LFS_SKIP_SMUDGE='1')
    return subprocess.run(['git', '-c', 'http.followRedirects=false',
                           '-c', 'core.hooksPath=' + os.devnull,
                           '-c', 'submodule.recurse=false', *args],
                          cwd=ROOT, env=env, text=True, check=True,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8", errors="replace", timeout=120).stdout.strip()


def fetch():
    if git('ls-remote', '--get-url', URL) != URL:
        raise RuntimeError('Git URL rewrite detected')
    git('fetch', '--no-tags', '--no-recurse-submodules', '--no-auto-maintenance',
        URL, '+refs/heads/' + BRANCH + ':' + CANDIDATE)
    return git('rev-parse', CANDIDATE)


def versions():
    return git('for-each-ref', '--sort=-refname', '--format=%(objectname)', HISTORY).splitlines()


def require_clean_checkout():
    tracked = git('status', '--porcelain', '--untracked-files=no')
    others = git('ls-files', '--others', '--exclude-standard', '--', '.',
                 ':(exclude,glob)config/import/*.json', ':(exclude,glob)config/*.json.bak-adb')
    if tracked or others:
        paths = '、'.join((tracked or others).splitlines()[:3])
        raise RuntimeError(f'请先提交或暂存到 stash，再切换版本（{paths}）')
    branch = git('branch', '--show-current')
    if branch and branch != BRANCH:
        raise RuntimeError('请先切换到 ' + BRANCH)
    return branch


def switch(expected, selected, rollback=None):
    """Keep branch history intact on rollback. Never discard a local edit."""
    lock = Path(git('rev-parse', '--absolute-git-dir')) / 'ap-maintenance.lock'
    lock.touch(exist_ok=False)
    try:
        branch = require_clean_checkout()
        current = git('rev-parse', 'HEAD')
        if rollback is None:
            target = git('rev-parse', '--verify', CANDIDATE + '^{commit}')
            git('merge-base', '--is-ancestor', current, target)
        else:
            choices = [v for v in versions() if v != current]
            if rollback == 'previous' and choices:
                target = choices[0]
            elif rollback in choices:
                target = rollback
            else:
                raise RuntimeError('没有匹配的本地回退记录')
        if current != expected or target != selected:
            raise RuntimeError('版本已变化，请重新检查')
        if current == target:
            return current
        # Never downgrade into an upstream build without the offline policy.
        git('cat-file', '-e', target + ':maintain.py')
        if BRANCH == 'master':
            git('cat-file', '-e', target + ':local_policy.py')
        git('update-ref', HISTORY + str(time.time_ns()), current)
        # CLI switches also need the supervisor's offline dependency reconciliation.
        if BRANCH == 'master' and git('diff', '--name-only', current, target, '--', 'uv.lock', 'pyproject.toml'):
            marker = ROOT / 'config/webui-dependency-sync-pending'
            marker.parent.mkdir(exist_ok=True)
            marker.write_text('pending\n', encoding='utf-8')
        if rollback is None and branch:
            git('merge', '--ff-only', '--no-overwrite-ignore', target)
        else:
            git('checkout', '--detach', '--no-overwrite-ignore', target)
        return target
    finally:
        lock.unlink(missing_ok=True)



def describe(sha):
    return {"sha": sha, "label": sha[:10] + " · " + git("show", "-s", "--format=%cs · %s", sha)}


def run(action, current, selected):
    if not (ROOT / ".git").exists():
        raise RuntimeError("核心目录不是 Git 工作区，请检查 AZURPILOT_REPO_DIR")
    head = git("rev-parse", "HEAD")
    if action == "history":
        return dict(current=describe(head), choices=[describe(v) for v in dict.fromkeys(versions()) if v != head])
    if action == "check":
        target = fetch()
        result = dict(current=describe(head), candidate=describe(target), choices=[])
        if head == target:
            result["message"] = "当前已是最新版本"
        elif git("merge-base", head, target) != head:
            result["message"] = "本地版本领先或历史已分叉，无法直接更新"
        else:
            result["choices"] = [result["candidate"]]
        return result
    if action in ("apply", "rollback"):
        switch(current, selected, selected if action == "rollback" else None)
        return dict(done=True)
    raise RuntimeError("未知操作")


if __name__ == "__main__":
    try:
        print(json.dumps(run(*sys.argv[1:])))
    except subprocess.CalledProcessError as error:
        cmd = error.cmd[7]
        message = {"fetch": "获取失败，请检查网络和 GitHub 仓库权限",
                   "cat-file": "目标版本缺少本地维护功能，已阻止切换",
                   "merge-base": "版本历史不兼容，请重新检查"}.get(cmd, "Git 操作失败，请检查核心工作区和文件占用")
        print(json.dumps(dict(error=message)))
    except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
        print(json.dumps(dict(error=str(error))))
