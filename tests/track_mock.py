"""Pretend AniList, MyAnimeList and Trakt for testing Lumen's tracking without real accounts.
Run: python track_mock.py PORT LUMEN_PORT   (Lumen gets LUMEN_TRACK_MOCK=http://127.0.0.1:PORT)
GET /state shows what was sent."""
import json, sys, time, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, LUMEN = int(sys.argv[1]), int(sys.argv[2])
STATE = {
    "anilist": {"entries": {"101": {"status": "CURRENT", "progress": 1, "score": 0}}},  # you read ch.1 on AniList already
    "mal": {"entries": {}, "challenge": {}},
    "trakt": {"history": [], "polls": 0},
}
AL_TOKEN, MAL_TOKEN, TRAKT_TOKEN = "al-secret-token", "mal-access", "trakt-access"
MEDIA = {
    "MANGA": [{"id": 101, "title": {"romaji": "Tesuto Manga", "english": "Test Manga"}, "format": "MANGA", "episodes": None, "chapters": 3, "status": "FINISHED", "coverImage": {"medium": ""}, "startDate": {"year": 2020}, "siteUrl": "https://anilist.co/manga/101"}],
    "ANIME": [{"id": 201, "title": {"romaji": "Tesuto Anime", "english": "My Show"}, "format": "TV", "episodes": 12, "chapters": None, "status": "FINISHED", "coverImage": {"medium": ""}, "startDate": {"year": 2021}, "siteUrl": "https://anilist.co/anime/201"}],
}


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def send(self, code, body=None, headers=None):
        raw = b"" if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
        self.send_response(code)
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        if body is not None:
            self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def body(self):
        n = int(self.headers.get("content-length") or 0)
        return self.rfile.read(n).decode() if n else ""

    def auth(self, tok):
        return self.headers.get("authorization") == f"Bearer {tok}"

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = dict(urllib.parse.parse_qsl(u.query))
        p = u.path
        if p == "/state":
            return self.send(200, STATE)
        if p == "/anilist-web/api/v2/oauth/authorize":
            return self.send(302, None, {"Location": f"http://localhost:{LUMEN}/api/track/anilist/callback#access_token={AL_TOKEN}&token_type=Bearer&expires_in=31536000"})
        if p == "/mal-web/v1/oauth2/authorize":
            STATE["mal"]["challenge"][q["state"]] = q["code_challenge"]
            return self.send(302, None, {"Location": f"{q['redirect_uri']}?code=code-{q['state']}&state={q['state']}"})
        if p.startswith("/mal/"):
            if not self.auth(MAL_TOKEN):
                return self.send(401, {"error": "invalid_token"})
            if p == "/mal/users/@me":
                return self.send(200, {"id": 1, "name": "ruy_mal"})
            if p == "/mal/manga":
                return self.send(200, {"data": [{"node": {"id": 301, "title": "Test Manga", "num_chapters": 3, "media_type": "manga", "main_picture": {"medium": ""}, "alternative_titles": {"en": "Test Manga"}}}]})
            if p == "/mal/manga/301":
                e = STATE["mal"]["entries"].get("301")
                return self.send(200, {"id": 301, "num_chapters": 3, **({"my_list_status": e} if e else {})})
        if p.startswith("/trakt/"):
            if not self.auth(TRAKT_TOKEN):
                return self.send(401, {})
            if p == "/trakt/users/settings":
                return self.send(200, {"user": {"username": "ruy_trakt"}})
            if p == "/trakt/sync/watched/movies":
                return self.send(200, [{"movie": {"ids": {"imdb": "tt7000001"}}}])
            if p == "/trakt/sync/watched/shows":
                return self.send(200, [])
        self.send(404, {"error": "not found " + p})

    def do_PATCH(self):
        p = urllib.parse.urlparse(self.path).path
        if p == "/mal/manga/301/my_list_status" and self.auth(MAL_TOKEN):
            f = dict(urllib.parse.parse_qsl(self.body()))
            STATE["mal"]["entries"]["301"] = {"status": f["status"], "score": int(f["score"]), "num_chapters_read": int(f["num_chapters_read"])}
            return self.send(200, STATE["mal"]["entries"]["301"])
        self.send(404, {})

    def do_POST(self):
        p = urllib.parse.urlparse(self.path).path
        raw = self.body()
        if p == "/anilist":
            b = json.loads(raw)
            qy, v = b["query"], b.get("variables", {})
            authed = self.auth(AL_TOKEN)
            if "Viewer" in qy:
                return self.send(200, {"data": {"Viewer": {"id": 9, "name": "ruy_al"}}} if authed else {"errors": [{"message": "Invalid token", "status": 401}]})
            if "Page(" in qy:
                return self.send(200, {"data": {"Page": {"media": [m for m in MEDIA[v["t"]] if v["q"].lower() in (m["title"]["english"] + m["title"]["romaji"]).lower()]}}})
            if "SaveMediaListEntry" in qy:
                if not authed:
                    return self.send(401, {"errors": [{"message": "Unauthorized", "status": 401}]})
                STATE["anilist"]["entries"][str(v["id"])] = {"status": v["s"], "progress": v["p"], "score": v["sc"]}
                return self.send(200, {"data": {"SaveMediaListEntry": {"id": 1}}})
            if "Media(id" in qy:
                m = next(x for t in MEDIA.values() for x in t if x["id"] == v["id"])
                e = STATE["anilist"]["entries"].get(str(v["id"]))
                return self.send(200, {"data": {"Media": {"episodes": m["episodes"], "chapters": m["chapters"], "mediaListEntry": ({"status": e["status"], "progress": e["progress"], "score": e["score"] / 10} if e and authed else None)}}})
        if p == "/mal-web/v1/oauth2/token":
            f = dict(urllib.parse.parse_qsl(raw))
            st = f.get("code", "").removeprefix("code-")
            if f.get("grant_type") == "authorization_code" and STATE["mal"]["challenge"].get(st) == f.get("code_verifier") and f.get("client_id") == "mal-client":
                return self.send(200, {"access_token": MAL_TOKEN, "refresh_token": "mal-refresh", "expires_in": 2678400, "token_type": "Bearer"})
            return self.send(400, {"error": "invalid_grant", "message": "bad verifier"})
        if p == "/trakt/oauth/device/code":
            return self.send(200, {"device_code": "dev123", "user_code": "ABCD1234", "verification_url": "https://trakt.tv/activate", "expires_in": 600, "interval": 1})
        if p == "/trakt/oauth/device/token":
            b = json.loads(raw)
            STATE["trakt"]["polls"] += 1
            if b.get("client_secret") != "trakt-secret":
                return self.send(401, {})
            if STATE["trakt"]["polls"] < 2:
                return self.send(400, {})  # waiting for the user
            return self.send(200, {"access_token": TRAKT_TOKEN, "refresh_token": "trakt-refresh", "expires_in": 7776000, "created_at": int(time.time())})
        if p == "/trakt/sync/history":
            if not self.auth(TRAKT_TOKEN):
                return self.send(401, {})
            STATE["trakt"]["history"].append(json.loads(raw))
            return self.send(201, {"added": {"movies": 0, "episodes": 1}})
        self.send(404, {"error": "not found " + p})


ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
