/* Speech to English text, for subtitles (src/ears.rs). A thin layer over sherpa-onnx (Apache-2.0): finding where someone
 * speaks (Silero VAD, MIT) and writing it down in English (Whisper, MIT). The library is opened when it's needed, so
 * Lumen starts without it. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
void *ears_open(const char *a, const char *b, const char *c, const char *d, const char *e, const char *f, int g, char *err, int n) { snprintf(err, n, "Not on Windows"); return 0; }
void ears_feed(void *e, const float *s, int n) {}
void ears_flush(void *e) {}
int ears_next(void *e, double *a, double *b, char *t, int n, char *l, int m) { return 0; }
void ears_language(void *e, const char *l) {}
void ears_close(void *e) {}
#else
#include <dlfcn.h>
#include "sherpa-onnx-c-api.h"

#define FUNCS(X) X(SherpaOnnxCreateOfflineRecognizer) X(SherpaOnnxOfflineRecognizerSetConfig) X(SherpaOnnxDestroyOfflineRecognizer) \
  X(SherpaOnnxCreateOfflineStream) X(SherpaOnnxAcceptWaveformOffline) X(SherpaOnnxDecodeOfflineStream) X(SherpaOnnxDestroyOfflineStream) \
  X(SherpaOnnxGetOfflineStreamResult) X(SherpaOnnxDestroyOfflineRecognizerResult) X(SherpaOnnxCreateVoiceActivityDetector) \
  X(SherpaOnnxDestroyVoiceActivityDetector) X(SherpaOnnxVoiceActivityDetectorAcceptWaveform) X(SherpaOnnxVoiceActivityDetectorEmpty) \
  X(SherpaOnnxVoiceActivityDetectorFront) X(SherpaOnnxVoiceActivityDetectorPop) X(SherpaOnnxVoiceActivityDetectorFlush) X(SherpaOnnxDestroySpeechSegment)
#define FIELD(f) __typeof__(&f) f;
typedef struct {
  struct { FUNCS(FIELD) } so;
  const SherpaOnnxOfflineRecognizer *rec;
  const SherpaOnnxVoiceActivityDetector *vad;
  SherpaOnnxOfflineRecognizerConfig cfg;
  char lang[16];
} ears;

void ears_close(void *p) {
  ears *e = p;
  if (!e) return;
  if (e->rec) e->so.SherpaOnnxDestroyOfflineRecognizer(e->rec);
  if (e->vad) e->so.SherpaOnnxDestroyVoiceActivityDetector(e->vad);
  free((void *)e->cfg.model_config.whisper.encoder);
  free((void *)e->cfg.model_config.whisper.decoder);
  free((void *)e->cfg.model_config.tokens);
  free(e);
}
void *ears_open(const char *lib, const char *encoder, const char *decoder, const char *tokens, const char *vad, const char *lang, int threads, char *err, int n) {
  void *h = dlopen(lib, RTLD_NOW | RTLD_LOCAL);
  if (!h) { snprintf(err, n, "%s", dlerror()); return 0; }
  ears *e = calloc(1, sizeof *e);
#define LOAD(f) if (!(*(void **)&e->so.f = dlsym(h, #f))) { snprintf(err, n, "%s is missing", #f); free(e); return 0; }
  FUNCS(LOAD)
  snprintf(e->lang, sizeof e->lang, "%s", lang);
  e->cfg.feat_config.sample_rate = 16000;
  e->cfg.feat_config.feature_dim = 80;
  e->cfg.decoding_method = "greedy_search";
  e->cfg.model_config.num_threads = threads;
  e->cfg.model_config.provider = "cpu";
  e->cfg.model_config.tokens = strdup(tokens);
  e->cfg.model_config.model_type = "whisper";
  e->cfg.model_config.whisper.encoder = strdup(encoder);
  e->cfg.model_config.whisper.decoder = strdup(decoder);
  e->cfg.model_config.whisper.language = e->lang;
  e->cfg.model_config.whisper.task = "translate";
  e->cfg.model_config.whisper.tail_paddings = 300;
  e->rec = e->so.SherpaOnnxCreateOfflineRecognizer(&e->cfg);
  SherpaOnnxVadModelConfig v;
  memset(&v, 0, sizeof v);
  v.silero_vad.model = vad;
  v.silero_vad.threshold = 0.45f;
  v.silero_vad.min_silence_duration = 0.35f;
  v.silero_vad.min_speech_duration = 0.25f;
  v.silero_vad.max_speech_duration = 12.0f;
  v.silero_vad.window_size = 512;
  v.sample_rate = 16000;
  v.num_threads = 1;
  v.provider = "cpu";
  e->vad = e->so.SherpaOnnxCreateVoiceActivityDetector(&v, 60);
  if (!e->rec || !e->vad) { snprintf(err, n, "The files for listening are damaged"); ears_close(e); return 0; }
  return e;
}
void ears_feed(void *p, const float *s, int n) { ears *e = p; for (int i = 0; i + 512 <= n; i += 512) e->so.SherpaOnnxVoiceActivityDetectorAcceptWaveform(e->vad, s + i, 512); }
void ears_flush(void *p) { ears *e = p; e->so.SherpaOnnxVoiceActivityDetectorFlush(e->vad); }
/* "" = found out per piece */
void ears_language(void *p, const char *lang) {
  ears *e = p;
  snprintf(e->lang, sizeof e->lang, "%s", lang);
  e->so.SherpaOnnxOfflineRecognizerSetConfig(e->rec, &e->cfg);
}
/* The next piece where someone speaks: 1 = here it is, 0 = none yet. Times in seconds from the first sample. */
int ears_next(void *p, double *start, double *end, char *text, int n, char *lang, int m) {
  ears *e = p;
  if (e->so.SherpaOnnxVoiceActivityDetectorEmpty(e->vad)) return 0;
  const SherpaOnnxSpeechSegment *s = e->so.SherpaOnnxVoiceActivityDetectorFront(e->vad);
  *start = s->start / 16000.0;
  *end = (s->start + s->n) / 16000.0;
  const SherpaOnnxOfflineStream *st = e->so.SherpaOnnxCreateOfflineStream(e->rec);
  e->so.SherpaOnnxAcceptWaveformOffline(st, 16000, s->samples, s->n);
  e->so.SherpaOnnxDecodeOfflineStream(e->rec, st);
  const SherpaOnnxOfflineRecognizerResult *r = e->so.SherpaOnnxGetOfflineStreamResult(st);
  snprintf(text, n, "%s", r && r->text ? r->text : "");
  snprintf(lang, m, "%s", r && r->lang ? r->lang : "");
  if (r) e->so.SherpaOnnxDestroyOfflineRecognizerResult(r);
  e->so.SherpaOnnxDestroyOfflineStream(st);
  e->so.SherpaOnnxDestroySpeechSegment(s);
  e->so.SherpaOnnxVoiceActivityDetectorPop(e->vad);
  return 1;
}
#endif
