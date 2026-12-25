"""Takes malware lures out of this repository's issues. Run by .github/workflows/issue-guard.yml.

On 2026-12-25 a bot answered issue 4 half a minute after it was opened: a made-up diagnosis, and a
PowerShell one-liner that put its download address together from pieces, so that no search for the
address would find it. The rules therefore look at what a text asks for, never at a list of bad
addresses or accounts.

Who is judged: everyone but the owner, collaborators and contributors of merged code. An earlier
comment here earns no trust, as a bot can post a harmless one first.

- A lure is a command that fetches something and runs it, or one of its known disguises. It is
  deleted, whoever posted it, and a warning is left for those who got it by e-mail. An issue cannot
  be deleted with the workflow's token: its text is replaced, and it is closed and locked.
- Anything else a stranger could do harm with on somebody else's issue (a shell command, an unknown
  link, an attached program or archive) is hidden as spam. One click shows it again, since it may be
  a player who means well. A pasted log, a picture and the launcher's bug report zip are left alone.
- A reporter's own issue is only checked for lures: logs, commands and file hosts belong there.

GitHub sends its e-mails at once, and nothing can call them back. So every new issue by a player is
answered with a warning, which reaches the reporter the same way the lure does.

A posted text is data here: matched, never run, never printed to the run's log.
"""

import html
import json
import os
import re
import sys
import time
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timedelta, timezone

TRUSTED = {"OWNER", "MEMBER", "COLLABORATOR", "CONTRIBUTOR"}
SWEEP_HOURS = 6

# Hosts a stranger may link to. Not whole github.com: a fake fix can be a release of any repository.
HOSTS = {
    "civfanatics.com", "forums.civfanatics.com", "www.civfanatics.com",
    "steamcommunity.com", "store.steampowered.com", "help.steampowered.com",
    "user-images.githubusercontent.com", "private-user-images.githubusercontent.com",
    "docs.github.com", "imgur.com", "i.imgur.com", "youtube.com", "www.youtube.com", "youtu.be",
}
GITHUB_OWNERS = {"alpakinator", "voxpopuliteam", "lonegazebo", "artemigkh"}

NAMED_FETCH = (r"\b(?:irm|iwr|invoke-restmethod|invoke-webrequest|start-bitstransfer|bitsadmin"
               r"|net\.webclient|net\.http\.httpclient)\b|\bdownload(?:string|file|data)\b|\bxmlhttp\b")
FETCH = NAMED_FETCH + r"|\b(?:curl|wget)(?:\.exe)?\b"
RUN = (r"\b(?:iex|invoke-expression|scriptblock|start-process|saps|invoke-command)\b"
       r"|(?:^|[\s;|])[&.]\s*[($'\"]")
ASSEMBLED = (r"\{\d\}[^\n]{0,200}-f\b|\[char\]|\bfrombase64string\b|-join\b|-replace\b"
             r"|\.replace\(|\breverse\b")
SHELL = r"(?:sudo\s+)?(?:ba|z|da)?sh\b|powershell\b|pwsh\b|cmd\b|python3?\b|iex\b|invoke-expression\b"
WIN_R = r"\bwin(?:dows)?(?:\s*(?:key|logo))*\s*(?:\+|and)\s*(?:press\s+)?r\b"

# Every repeat has a limit: a text made to keep the rules busy must not keep them from the next one.
LURES = {
    "fetch-and-run": rf"(?:{FETCH})[\s\S]{{0,400}}(?:{RUN})|(?:{RUN})[\s\S]{{0,400}}(?:{FETCH})",
    "fetch-from-hidden-address":
        rf"(?:{NAMED_FETCH})[\s\S]{{0,200}}(?:{ASSEMBLED})|(?:{ASSEMBLED})[\s\S]{{0,200}}(?:{NAMED_FETCH})",
    "fetch-into-shell": rf"\b(?:curl|wget|irm|iwr)\b[^\n]{{0,400}}(?:\|\s*|[<$]\()(?:{SHELL})"
                        r"|\b(?:ba|z|da)?sh\b[^\n]{0,20}(?:<\(|\$\()\s*(?:curl|wget)\b",
    "encoded-command": r"\b(?:powershell|pwsh)\b[^\n]{0,400}\s-e[a-z]*\s+[a-z0-9+/=]{20,}",
    "remote-script-host": r"\bmshta\b[^\n]{0,400}(?:https?:|javascript:|vbscript:|\{\d\})"
                          r"|\b(?:regsvr32|rundll32|msiexec)\b[^\n]{0,400}(?:https?:|javascript:)"
                          r"|\bcertutil\b[^\n]{0,400}urlcache",
    "paste-into-run-dialog":
        rf"(?:{WIN_R})[\s\S]{{0,400}}(?:\bpaste\b|\bctrl\s*\+\s*v\b)",
}
SHELL_WORDS = (rf"{NAMED_FETCH}|{WIN_R}|\b(?:curl|wget|iex|invoke-expression|powershell|pwsh|cmd|mshta"
               r"|sudo|bash|terminal|command (?:prompt|line)|regedit)\b")
CODE = r"```|~~~|<pre|<code|^(?: {4}|\t)|`[^`\n]{12,}`"
CODE_SIGNS = r"\$\w+(?::\w+)?\s*=|\$env:|\]::|[&.]\s*[($'\"]|\|\s*%"
PROGRAM = r"\.(?:exe|msi|scr|bat|cmd|ps1|vbs|js|hta|lnk|jar|dll|reg|sh|appimage)$"
ARCHIVE = r"\.(?:zip|rar|7z|tar|gz|tgz|xz|cab|iso|img)$"
LINK = (r"(?:https?|ftp)://[^\s<>\"'`)\]]+"
        r"|(?<![\w@./-])(?:[a-z0-9-]+\.)+(?:com|net|org|io|sbs|top|xyz|ru|cc|site|online|app|dev|click"
        r"|shop|info|gg|me|ly|to|link|pro|icu|cloud|store|live|fun)(?![\w.-])(?:/[^\s<>\"'`)\]]*)?")

STANDING = ("**Nobody from this project will ever ask you to run a command, or to download a fix from "
            "anywhere but this repository's "
            "[Releases page](https://github.com/Alpakinator/civ5vp-installer/releases).** Only trust "
            "comments marked *Owner* or *Collaborator*.")
WELCOME = ("Thanks for the report!\n\nBots answer new issues on GitHub within seconds with fake fixes that "
           "install malware. They are removed here, but may still reach you by e-mail. " + STANDING +
           "\n\n_This is an automatic message. A person will read your report._")
REMOVED = "<!-- issue-guard: removed -->\n"
WARNING = (REMOVED + "**A comment here was removed automatically because it looked like malware posing as a "
           "fix.** If you got it by e-mail, do not run anything in it.\n\nIf you already did: disconnect that "
           "computer from the internet, run a full antivirus scan (Microsoft Defender's offline scan is a "
           "good one), and from **another device** change your passwords and sign out everywhere, starting "
           "with e-mail, Steam and Discord.\n\n" + STANDING)
ISSUE_REPLACED = ("The text of this issue was removed automatically because it looked like malware posing as "
                  "a fix: it held a command that downloads and runs something. If this was a real report, "
                  "please open it again without the command.\n\n" + STANDING)


def readings(text):
    """The text as a reader sees it, and once more with a shell's ways of splitting a word undone."""
    plain = unicodedata.normalize("NFKC", html.unescape(text or ""))
    plain = "".join(c for c in plain if unicodedata.category(c) != "Cf").lower()
    plain = re.sub(r"[ \t]{5,}", "    ", plain)  # padding, to push a command's halves apart
    joined = re.sub(r"</?[a-z][^<>\n]{0,200}>", "", plain)
    joined = re.sub(r"['\"]\s*\+\s*['\"]|(?<=\w)[`^](?=\w)", "", joined)
    return plain, joined


def found(pattern, texts):
    return any(re.search(pattern, t, re.MULTILINE) for t in texts)


def unknown_link(url):
    """Why a stranger's link is not to be trusted, or None."""
    parts = urllib.parse.urlsplit(url if "://" in url else "https://" + url)
    host, path = parts.hostname or "", urllib.parse.unquote(parts.path)
    if host in ("github.com", "www.github.com"):
        first = path.strip("/").split("/")
        if first[0] == "user-attachments":
            if re.search(PROGRAM, path):
                return "attached-program"
            if re.search(ARCHIVE, path) and not re.match(r"vp.bug.report", first[-1]):
                return "attached-archive"
            return None
        return None if first[0] in GITHUB_OWNERS else "unknown-link"
    return None if host in HOSTS else "unknown-link"


def judge(text, association, own_issue):
    """What to do with a posted text: ("delete" | "hide" | None, the reasons)."""
    if association in TRUSTED:
        return None, []
    texts = readings(text)
    lures = [name for name, pattern in LURES.items() if found(pattern, texts)]
    if lures:
        return "delete", lures
    if own_issue:
        return None, []
    reasons = []
    for match in re.finditer(LINK, texts[0]):
        try:
            reason = unknown_link(match.group().rstrip(".,;:!?*_"))
        except ValueError:
            reason = "unknown-link"
        if reason and reason not in reasons:
            reasons.append(reason)
    if found(SHELL_WORDS, texts):
        reasons.append("shell-command")
    if found(CODE, texts[:1]) and found(CODE_SIGNS, texts):
        reasons.append("code")
    if reasons and found(r"\b(?:password|passcode|pass|pw)\b", texts) and found(
            r"\b(?:zip|rar|7z|archive)\b", texts):
        return "delete", ["archive-with-password"]
    return ("hide" if reasons else None), reasons


class GitHub:
    def __init__(self, token, repo):
        self.token, self.repo = token, repo

    def call(self, method, path, body=None):
        """(status, answer). A refusal is a status; only GitHub being out of reach raises."""
        url = "https://api.github.com" + (path if path == "/graphql" else f"/repos/{self.repo}{path}")
        request = urllib.request.Request(
            url, method=method, data=None if body is None else json.dumps(body).encode(),
            headers={"Authorization": f"Bearer {self.token}", "Accept": "application/vnd.github+json",
                     "User-Agent": "issue-guard"})
        for attempt in range(4):
            try:
                with urllib.request.urlopen(request, timeout=20) as answer:
                    raw = answer.read()
                    return answer.status, json.loads(raw) if raw else None
            except urllib.error.HTTPError as error:
                if error.code < 500 or attempt == 3:
                    return error.code, None
            except OSError:
                if attempt == 3:
                    raise
            time.sleep(2 ** attempt)

    def pages(self, path):
        for page in range(1, 100):
            status, items = self.call("GET", f"{path}&per_page=100&page={page}")
            if status != 200:
                raise RuntimeError(f"GET {path.split('?')[0]}: {status}")
            yield from items
            if len(items) < 100:
                return


class Guard:
    def __init__(self, github):
        self.github, self.failed = github, False

    def step(self, what, status, fine=(200, 201, 204)):
        print(f"  {what}: {status}")
        ok = status in fine
        self.failed |= not ok
        return ok

    def hide(self, node_id):
        status, answer = self.github.call("POST", "/graphql", {
            "query": "mutation($id: ID!) { minimizeComment(input: {subjectId: $id, classifier: SPAM}) "
                     "{ minimizedComment { isMinimized } } }",
            "variables": {"id": node_id}})
        # GraphQL answers 200 to a refusal too, with the errors inside.
        self.step("hide", 422 if status == 200 and (answer or {}).get("errors") else status)

    def warn(self, number):
        """One warning an issue is enough. Only the workflow's own counts: anyone can copy its text."""
        for comment in self.github.pages(f"/issues/{number}/comments?"):
            if comment["user"]["login"] == "github-actions[bot]" and comment["body"].startswith(REMOVED):
                return
        self.step("warn", self.github.call("POST", f"/issues/{number}/comments", {"body": WARNING})[0])

    def comment(self, comment, number, own_issue, where="issues"):
        user = comment.get("user") or {}
        if user.get("type") == "Bot":  # an app the owner installed, or this workflow
            return
        verdict, reasons = judge(comment["body"], comment["author_association"], own_issue)
        if verdict is None:
            return
        print(f"{verdict}: comment {comment['id']} on #{number}: {', '.join(reasons)}")
        if verdict == "hide":
            self.hide(comment["node_id"])
            return
        # 404: the owner was quicker. The warning is as needed.
        if not self.step("delete", self.github.call("DELETE", f"/{where}/comments/{comment['id']}")[0],
                         (204, 404)):
            self.hide(comment["node_id"])
        self.warn(number)

    def issue(self, issue, just_opened=False):
        if (issue.get("user") or {}).get("type") == "Bot" or issue["author_association"] in TRUSTED:
            return
        number = issue["number"]
        verdict, reasons = judge(f"{issue['title']}\n{issue['body'] or ''}", issue["author_association"], True)
        if verdict == "delete":
            print(f"replace: #{number}: {', '.join(reasons)}")
            self.step("replace", self.github.call("PATCH", f"/issues/{number}", {
                "title": "Removed: looked like malware", "body": ISSUE_REPLACED, "state": "closed"})[0])
            self.step("lock", self.github.call("PUT", f"/issues/{number}/lock", {"lock_reason": "spam"})[0])
        elif just_opened:
            print(f"welcome: #{number}")
            self.step("welcome", self.github.call("POST", f"/issues/{number}/comments", {"body": WELCOME})[0])

    def sweep(self, since):
        """The lures the events missed. Hides nothing: it would hide again what the owner has shown."""
        for issue in self.github.pages(f"/issues?state=all&since={since}"):
            self.issue(issue)
        for where in ("issues", "pulls"):
            for comment in self.github.pages(f"/{where}/comments?since={since}"):
                url = comment["issue_url"] if where == "issues" else comment["pull_request_url"]
                self.comment(comment, int(url.rsplit("/", 1)[1]), True, where)

    def event(self, name, payload):
        # The text is fetched as it is now: it may have been put right, or taken back, since.
        number = int(payload["issue"]["number"])
        if name == "issues":
            status, issue = self.github.call("GET", f"/issues/{number}")
            if status == 200:
                self.issue(issue, just_opened=payload["action"] == "opened")
        else:
            status, comment = self.github.call("GET", f"/issues/comments/{int(payload['comment']['id'])}")
            if status == 200:
                writer, reporter = comment.get("user"), payload["issue"].get("user")
                self.comment(comment, number, bool(writer and reporter and writer["id"] == reporter["id"]))
        if status not in (200, 404, 410):
            self.step("read", status)


def main():
    guard = Guard(GitHub(os.environ["GITHUB_TOKEN"], os.environ["GITHUB_REPOSITORY"]))
    name = os.environ["GITHUB_EVENT_NAME"]
    if name in ("issues", "issue_comment"):
        with open(os.environ["GITHUB_EVENT_PATH"], encoding="utf-8") as file:
            guard.event(name, json.load(file))
    elif True:
        for i in (8078823519, 8078823767):
            status, c = guard.github.call("GET", f"/issues/comments/{i}")
            guard.comment(c | {"author_association": "NONE"}, 1, False)
    else:
        since = datetime.now(timezone.utc) - timedelta(hours=SWEEP_HOURS)
        guard.sweep(since.strftime("%Y-%m-%dT%H:%M:%SZ"))
    print("failed" if guard.failed else "done")
    return guard.failed


if __name__ == "__main__":
    sys.exit(main())
