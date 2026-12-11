#!/usr/bin/env python3
"""Print a GitLab review form or find the caller's pending AiRC admission request."""
import argparse
import json
import os
import re
import sys
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlencode, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener


CONTACT_FIELD = "My public AiRC contact (paste the Contact from 'airc identity show'):"


MAX_RESPONSE = 8 * 1024 * 1024
LABEL = r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}"
ISSUE_TITLE = "AiRC access request for "


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None


def https_url(url):
    if not re.fullmatch(r"[!-~]+", url) or any(ch in url for ch in "?#@\\"):
        raise ValueError("Use a plain HTTPS GitLab URL.")
    parts = urlsplit(url)
    if (parts.scheme != "https" or not re.fullmatch(r"[a-z0-9][a-z0-9.-]*(?::[0-9]+)?", parts.netloc.lower())
            or parts.port == 0):
        raise ValueError("Use a plain HTTPS GitLab URL.")
    path = parts.path.removesuffix("/")
    parts_path = path[1:].split("/") if path else []
    if any(not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.-]*", part) for part in parts_path):
        raise ValueError("Invalid GitLab URL path.")
    return "https://" + parts.netloc.lower(), path


def instance_url(url):
    origin, path = https_url(url)
    base = origin + path
    if len(base) > 256:
        raise ValueError("GitLab instance URL exceeds the AiRC forge address limit.")
    return base


def project_location(url, instance=None):
    origin, path = https_url(url)
    instance = instance_url(instance) if instance is not None else origin
    if not (origin + path).startswith(instance + "/"):
        raise ValueError("The intake project must be on the configured GitLab instance.")
    repository = (origin + path)[len(instance) + 1:]
    if len(repository.split("/")) < 2:
        raise ValueError("Expected a GitLab project path with its namespace.")
    return instance, repository


def gitlab(instance, route, body=None):
    token = os.environ.get("AIRC_GITLAB_TOKEN")
    trusted = os.environ.get("AIRC_GITLAB_INSTANCE", "")
    if not token or not trusted or instance_url(trusted) != instance:
        raise ValueError("Set AIRC_GITLAB_TOKEN and AIRC_GITLAB_INSTANCE for this exact GitLab instance.")
    headers = {"PRIVATE-TOKEN": token, "Accept": "application/json"}
    data = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(body).encode()
    request = Request(f"{instance}/api/v4/{route}", data=data, headers=headers)
    try:
        with build_opener(NoRedirect()).open(request, timeout=25) as response:
            payload = response.read(MAX_RESPONSE + 1)
    except HTTPError as error:
        raise ValueError(f"GitLab returned HTTP {error.code}. Check the project, account and permissions.") from None
    except (URLError, OSError) as error:
        raise ValueError("GitLab did not return a response.") from error
    if len(payload) > MAX_RESPONSE:
        raise ValueError("GitLab response exceeded the local limit.")
    return json.loads(payload)


def private_project(project):
    if (project.get("visibility") != "private" or project.get("issues_access_level") == "disabled"
            or project.get("issues_enabled") is False):
        raise ValueError("The intake must be a private GitLab project with issues enabled.")


def request_link(project_url, channel, resume=False, instance=None):
    if not re.fullmatch(LABEL, channel):
        raise ValueError("Use the project's short channel name (letters, digits, dots, hyphens or underscores).")
    instance, path = project_location(project_url, instance)
    project = gitlab(instance, "projects/" + quote(path, safe=""))
    private_project(project)
    canonical = project["web_url"].rstrip("/")
    if project_location(canonical, instance) != (instance, path):
        raise ValueError("The project returned a different GitLab repository.")
    title = ISSUE_TITLE + channel
    if resume:
        # Ask for the signed-in user's own confidential issues. An exact title
        # identifies the channel within this project's review queue.
        query = {"scope": "created_by_me", "state": "opened", "confidential": "true",
                 "search": title, "in": "title", "per_page": 100}
        for page in range(1, 101):
            issues = gitlab(instance, f"projects/{int(project['id'])}/issues?" + urlencode({**query, "page": page}))
            for issue in issues:
                if issue["title"] == title and issue.get("confidential") is True:
                    return f"{canonical}/-/issues/{int(issue['iid'])}"
            if len(issues) < query["per_page"]:
                break
        else:
            raise ValueError("Too many open issues to confirm the pending request.")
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
    parser.add_argument("--instance", help="GitLab HTTPS base URL, required for a deployment under a path")
    parser.add_argument("--resume", action="store_true",
                        help="return your pending confidential request if present, otherwise the form")
    args = parser.parse_args()
    try:
        print(request_link(args.project_url, args.channel, args.resume, args.instance))
    except (OSError, ValueError, TypeError, KeyError) as error:
        parser.exit(1, f"request-channel-access: {error}\n")


if __name__ == "__main__":
    main()
