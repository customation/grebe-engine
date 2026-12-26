/* SPDX-License-Identifier: MIT
 *
 * The four POSIX calls Grebe's eval_puretd.cpp makes, for the Windows build.
 *
 * nn_load reads a path, so Grebe writes its weights to a temporary file and
 * loads that. The file must be opened in binary mode: a text-mode write would
 * turn every 0x0A byte of the network into two. The directory is TMPDIR, which
 * src/engine.rs sets on Windows, where nothing else does. */
#ifndef GREBE_ENGINE_WINDOWS_UNISTD_H
#define GREBE_ENGINE_WINDOWS_UNISTD_H

#include <fcntl.h>
#include <io.h>
#include <share.h>
#include <string.h>
#include <sys/stat.h>

typedef long long ssize_t;

static inline int mkstemp (char* path) {
  int fd = -1;
  if (_mktemp_s(path, strlen(path) + 1) != 0) return -1;
  if (_sopen_s(&fd, path, _O_CREAT | _O_EXCL | _O_RDWR | _O_BINARY, _SH_DENYNO, _S_IREAD | _S_IWRITE) != 0) return -1;
  return fd;
}

static inline ssize_t grebe_write (int fd, const void* data, size_t len) {
  const size_t most = 1u << 30;
  return _write(fd, data, (unsigned)(len < most ? len : most));
}

#define write grebe_write
#define close _close
#define unlink _unlink

#endif
