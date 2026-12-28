/* C ABI between the Rust daemon and Cycles. Mirrored by crates/engine/src/ffi.rs.
 * Every function returns 0 on success; ar_error() then describes the last failure. */
#pragma once
#include <stdint.h>
#ifdef AR_BRIDGE_BUILD
#  define AR_API extern "C" __declspec(dllexport)
#else
#  define AR_API extern "C" __declspec(dllimport)
#endif
#define AR_ABI_VERSION 2

typedef struct ArCtx ArCtx;

typedef struct ArTex {
  const char *path; /* UTF-8, null when the slot is unused. */
  int32_t uv, srgb, nearest;
  int32_t wrap_s, wrap_t; /* 0 repeat, 1 clamp, 2 mirror */
  int32_t has_xform;
  float loc[2], rot, scale[2];
} ArTex;

typedef struct ArMaterial {
  float base[4];
  float metallic, roughness, ior, specular;
  float specular_tint[3];
  float transmission, coat, coat_roughness;
  float emission[3], emission_strength;
  int32_t alpha_mode; /* 0 opaque, 1 mask, 2 blend */
  float alpha_cutoff, normal_scale, coat_normal_scale;
  ArTex base_tex, mr_tex, normal_tex, emission_tex, transmission_tex, coat_tex, coat_roughness_tex,
      coat_normal_tex, specular_tex, specular_tint_tex;
} ArMaterial;

typedef struct ArMesh {
  const float *positions; /* xyz per vertex */
  const float *normals;   /* xyz per vertex or null for flat shading */
  const float *uv[2];     /* uv per vertex, v up, or null */
  const uint32_t *indices;
  uint32_t vertex_count, triangle_count;
} ArMesh;

typedef struct ArLight {
  int32_t type; /* 0 point, 1 spot, 2 sun, 3 area */
  float strength[3];
  float radius, spot_angle, spot_smooth, sun_angle, size[2];
  int32_t camera_visible;
} ArLight;

typedef struct ArCamera {
  float tfm[12]; /* row-major 3x4, camera looks along -Z (glTF/Blender convention) */
  int32_t ortho;
  float yfov, ymag, znear, zfar, aperture_radius, focus_distance;
} ArCamera;

typedef struct ArRender {
  int32_t width, height, samples, denoise, adaptive, seed;
  float threshold;
  int32_t max_bounces, diffuse_bounces, glossy_bounces, transmission_bounces, transparent_bounces;
  int32_t transparent;
} ArRender;

AR_API int32_t ar_abi_version(void);
AR_API const char *ar_error(void);
AR_API int32_t ar_create(const char *kernel_dir, const char *cache_dir, ArCtx **out);
AR_API const char *ar_device(ArCtx *);
AR_API void ar_destroy(ArCtx *);
/* id < 0 creates; the new id is written back. */
AR_API int32_t ar_material(ArCtx *, const ArMaterial *, int32_t *id);
AR_API int32_t ar_mesh(ArCtx *, const ArMesh *, int32_t material, int32_t *id);
AR_API int32_t ar_mesh_material(ArCtx *, int32_t mesh, int32_t material);
AR_API int32_t ar_mesh_remove(ArCtx *, int32_t mesh);
AR_API int32_t ar_object(ArCtx *, int32_t mesh, const float tfm[12], int32_t visible, int32_t *id);
AR_API int32_t ar_object_remove(ArCtx *, int32_t id);
AR_API int32_t ar_light(ArCtx *, const ArLight *, const float tfm[12], int32_t visible, int32_t *id);
AR_API int32_t ar_light_remove(ArCtx *, int32_t id);
AR_API int32_t ar_camera(ArCtx *, const ArCamera *);
AR_API int32_t ar_background(ArCtx *, const float color[3], float strength);
/* rgba: width*height*4 linear floats, top row first. */
AR_API int32_t ar_render(ArCtx *, const ArRender *, float *rgba, int32_t *samples_done);
/* Applies an OCIO display/view in place on linear Rec.709 RGBA. */
AR_API int32_t ar_ocio(const char *config, const char *view, const char *look, float exposure,
                       float *rgba, int32_t width, int32_t height);
