/* SPDX-License-Identifier: MIT
 *
 * Forced into Grebe's nn_simd.c by the Windows build. The C runtime there has
 * no aligned_alloc, and memory from its aligned heap may not go to free(). The
 * file frees aligned and plain blocks alike with free(), so all of its
 * allocations come from the aligned heap, and all of them go back to it. */
#ifndef GREBE_ENGINE_WINDOWS_ALIGNED_HEAP_H
#define GREBE_ENGINE_WINDOWS_ALIGNED_HEAP_H

#include <malloc.h>
#include <stdlib.h>
#include <string.h>

#define GREBE_HEAP_ALIGNMENT 64

static inline void* grebe_aligned_alloc (size_t alignment, size_t bytes) {
  return _aligned_malloc(bytes, alignment);
}

static inline void* grebe_malloc (size_t bytes) {
  return _aligned_malloc(bytes, GREBE_HEAP_ALIGNMENT);
}

static inline void* grebe_calloc (size_t count, size_t size) {
  void* p = _aligned_malloc(count * size, GREBE_HEAP_ALIGNMENT);
  if (p) memset(p, 0, count * size);
  return p;
}

#define aligned_alloc grebe_aligned_alloc
#define malloc grebe_malloc
#define calloc grebe_calloc
#define free _aligned_free

#endif
