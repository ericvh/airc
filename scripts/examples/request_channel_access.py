#!/usr/bin/env python3
"""Print a GitLab review form or find the caller's pending AiRC admission request."""
import argparse
from urllib.parse import urlencode

import gitlab_admission as gitlab


def request_link(project_url, channel, resume=False, instance=None):
    if not gitlab.LABEL.fullmatch(channel):
        raise ValueError("Use the project's short channel name (letters, digits, dots, hyphens or underscores).")
    location = gitlab.ProjectLocation.from_url(project_url, instance)
    project = gitlab.read_project(location, private=True)
    title = gitlab.TITLE_PREFIX + channel
    if resume:
        # Ask for the signed-in user's own confidential issues. An exact title
        # identifies the channel within this project's review queue.
        query = {"scope": "created_by_me", "state": "opened", "confidential": "true",
                 "search": title, "in": "title", "per_page": 100}
        for page in range(1, 101):
            issues = gitlab.call(location.instance, f"projects/{project.id}/issues?" + urlencode({**query, "page": page}))
            for issue in issues:
                if issue["title"] == title and issue.get("confidential") is True:
                    return f"{project.web_url}/-/issues/{gitlab.numeric_id(issue['iid'])}"
            if len(issues) < query["per_page"]:
                break
        else:
            raise ValueError("Too many open issues to confirm the pending request.")
    description = (f"Please review my request to join the {channel} AiRC channel.\n\n"
                   f"{gitlab.ROLE_FIELD} reader\n\n"
                   f"{gitlab.CONTACT_FIELD}\n\n"
                   "Project work requiring access:\n\n"
                   "Before submitting, check that this issue is confidential. "
                   "Keep invitation secrets, keys and endpoint addresses out of this form.")
    query = {"issue[issue_type]": "issue", "issue[title]": title,
             "issue[description]": description, "issue[confidential]": "true"}
    return project.web_url + "/-/work_items/new?" + urlencode(query)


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
