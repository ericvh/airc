#!/usr/bin/env python3
"""Print a GitLab review form or find the caller's pending AiRC admission request."""
import argparse
import json
import os
import re
import subprocess
import sys
from urllib.parse import quote, urlencode, urlsplit


CONTACT_FIELD = "My public AiRC contact (paste the Contact from 'airc identity show'):"


def project_location(url):
    parts = urlsplit(url)
    if (parts.scheme != "https" or not parts.hostname or parts.username is not None
            or parts.password is not None or parts.query or parts.fragment):
        raise ValueError("Use the HTTPS web URL of the private GitLab intake project.")
    host = parts.netloc.lower()
    path = parts.path.strip("/")
    if not re.fullmatch(r"[a-z0-9][a-z0-9.-]*(?::[0-9]+)?", host):
        raise ValueError("Invalid GitLab host.")
    segments = path.split("/")
    if len(segments) < 2 or any(not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.-]*", part)
                                 for part in segments):
        raise ValueError("Expected a project path, including its namespace.")
    return host, path


def gitlab(host, route, body=None):
    env = os.environ.copy()
    # Tokens supplied without a host belong to the default GitLab service.
    if env.get("GITLAB_HOST", "gitlab.com").lower() != host:
        for key in ("GITLAB_TOKEN", "GITLAB_ACCESS_TOKEN", "OAUTH_TOKEN", "CI_JOB_TOKEN"):
            env.pop(key, None)
    command = ["glab", "api", "--hostname", host, "--method", "GET" if body is None else "POST", route]
    if body is not None:
        command.extend(["--header", "Content-Type: application/json", "--input", "-"])
    result = subprocess.run(command, input=None if body is None else json.dumps(body),
                            env=env, capture_output=True, text=True, timeout=30)
    if result.returncode:
        raise ValueError("GitLab could not complete the admission request. Check your glab login and project access.")
    return json.loads(result.stdout)


def get(host, route):
    return gitlab(host, route)


def request_link(project_url, channel, resume=False):
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}", channel):
        raise ValueError("Use the project's short channel name (letters, digits, dots, hyphens or underscores).")
    host, path = project_location(project_url)
    project = get(host, "projects/" + quote(path, safe=""))
    if project.get("visibility") != "private" or project.get("issues_access_level") == "disabled" or project.get("issues_enabled") is False:
        raise ValueError("The intake must be a private GitLab project with issues enabled.")
    canonical = project["web_url"].rstrip("/")
    if project_location(canonical)[0] != host:
        raise ValueError("The project returned a different GitLab host.")
    title = f"AiRC access request for {channel}"
    if resume:
        # Ask for the signed-in user's own confidential issues. An exact title
        # identifies the channel within this project's review queue.
        query = {"scope": "created_by_me", "state": "opened", "confidential": "true",
                 "search": title, "in": "title", "per_page": 100}
        page = 1
        while True:
            issues = get(host, f"projects/{int(project['id'])}/issues?" + urlencode({**query, "page": page}))
            for issue in issues:
                if issue["title"] == title and issue.get("confidential") is True:
                    return f"{canonical}/-/issues/{int(issue['iid'])}"
            if len(issues) < query["per_page"]:
                break
            page += 1
    description = (f"Please review my request to join the {channel} AiRC channel.\n\n"
                   "Requested role (reader or writer): reader\n\n"
                   f"{CONTACT_FIELD}\n\n"
                   "Project work requiring access:\n\n"
                   "Before submitting, check that this issue is confidential. "
                   "Keep invitation secrets, keys and endpoint addresses out of this form.")
    query = {"issue[issue_type]": "issue", "issue[title]": title,
             "issue[description]": description, "issue[confidential]": "true"}
    return canonical + "/-/work_items/new?" + urlencode(query)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project_url", help="HTTPS URL of the private GitLab intake project")
    parser.add_argument("channel", help="channel name chosen by the operator")
    parser.add_argument("--resume", action="store_true",
                        help="return your pending confidential request if present, otherwise the form")
    args = parser.parse_args()
    try:
        print(request_link(args.project_url, args.channel, args.resume))
    except (OSError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"request-channel-access: {error}\n")


if __name__ == "__main__":
    main()
