/* Oracle driver: encode raw interleaved i16 PCM with the Shine 4.0 C
 * library (ref/shine40) at the library level, so output can be compared
 * byte-for-byte with the Rust port without CLI-level additions (the
 * shineenc binary prepends an Info frame, which would only add noise
 * to the comparison).
 *
 * Usage: oracle40 <rate> <bitrate> <channels> <mode> <quality> <in.pcm> <out.mp3>
 *   mode: 0 stereo, 1 joint stereo, 2 dual channel, 3 mono
 * The input length must be a whole number of samples-per-pass per channel;
 * the final partial pass (if any) is zero-padded, mirroring shineenc.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "shine.h"

int main(int argc, char **argv) {
  if (argc != 8) {
    fprintf(stderr, "usage: %s <rate> <bitrate> <channels> <mode> <quality> <in.pcm> <out.mp3>\n", argv[0]);
    return 2;
  }
  int rate = atoi(argv[1]);
  int bitrate = atoi(argv[2]);
  int channels = atoi(argv[3]);
  int mode = atoi(argv[4]);
  int quality = atoi(argv[5]);

  FILE *in = fopen(argv[6], "rb");
  if (!in) { perror(argv[6]); return 1; }
  FILE *out = fopen(argv[7], "wb");
  if (!out) { perror(argv[7]); return 1; }

  shine_config_t config;
  shine_set_config_mpeg_defaults(&config.mpeg);
  config.wave.channels = channels;
  config.wave.samplerate = rate;
  config.mpeg.mode = (enum shine_mode)mode;
  config.mpeg.bitrate = bitrate;
  config.mpeg.quality = quality;

  shine_t enc = shine_initialise(&config);
  if (!enc) { fprintf(stderr, "shine_initialise failed\n"); return 1; }

  int spp = shine_samples_per_pass(enc); /* per channel */
  int16_t *buf = malloc((size_t)spp * channels * sizeof(int16_t));
  size_t total = 0;
  for (;;) {
    size_t want = (size_t)spp * channels;
    size_t got = fread(buf, sizeof(int16_t), want, in);
    if (got == 0) break;
    if (got < want) memset(buf + got, 0, (want - got) * sizeof(int16_t));
    int written = 0;
    unsigned char *data = shine_encode_buffer_interleaved(enc, buf, &written);
    if (written < 0) { fprintf(stderr, "encode failed\n"); return 1; }
    if (written > 0) { fwrite(data, 1, (size_t)written, out); total += (size_t)written; }
    if (got < want) break;
  }
  int written = 0;
  unsigned char *data = shine_flush(enc, &written);
  if (written < 0) { fprintf(stderr, "flush failed\n"); return 1; }
  if (written > 0) { fwrite(data, 1, (size_t)written, out); total += (size_t)written; }

  fprintf(stderr, "wrote %zu bytes, delay %d\n", total, shine_encoder_delay(enc));
  shine_close(enc);
  fclose(in); fclose(out);
  free(buf);
  return 0;
}
