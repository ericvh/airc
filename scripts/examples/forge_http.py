"""HTTP and JSON rules shared by the forge clients."""
import json
from urllib.request import HTTPRedirectHandler


MAX_RESPONSE = 8 * 1024 * 1024


class NoRedirect(HTTPRedirectHandler):
    """Keep forge credentials on the original endpoint."""

    def redirect_request(self, *_args, **_kwargs):
        return None


class ResponseTooLarge(ValueError):
    """The response exceeds the forge client's local limit."""


def response_json(response, *, allow_empty=False):
    payload = response.read(MAX_RESPONSE + 1)
    if len(payload) > MAX_RESPONSE:
        raise ResponseTooLarge
    if allow_empty and not payload:
        return None
    return json.loads(payload)


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON object key")
        result[key] = value
    return result
