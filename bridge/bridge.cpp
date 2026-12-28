#include "bridge.h"

#include <cstring>
#include <map>
#include <string>

#include "device/device.h"

/* These must come first: where Shader or Geometry is only forward declared, the inline socket
 * setters of other nodes silently convert the pointer to bool. */
#include "scene/geometry.h"
#include "scene/shader.h"

#include "scene/background.h"
#include "scene/camera.h"
#include "scene/film.h"
#include "scene/integrator.h"
#include "scene/light.h"
#include "scene/mesh.h"
#include "scene/object.h"
#include "scene/pass.h"
#include "scene/scene.h"
#include "scene/shader_graph.h"
#include "scene/shader_nodes.h"
#include "session/buffers.h"
#include "session/output_driver.h"
#include "session/session.h"
#include "util/colorspace.h"
#include "util/hash.h"
#include "util/path.h"
#include "util/transform.h"
#include "util/windows.h"

#include <OpenColorIO/OpenColorIO.h>

using namespace ccl;

static thread_local std::string g_error;

template<typename F> static int32_t guard(F &&f)
{
  try {
    g_error.clear();
    f();
    return 0;
  }
  catch (const std::exception &e) {
    g_error = e.what();
  }
  catch (...) {
    g_error = "unknown C++ exception";
  }
  return 1;
}

[[noreturn]] static void fail(const std::string &message)
{
  throw std::runtime_error(message);
}

/* Copies the finished frame out of Cycles, flipping it to top row first. */
class MemoryDriver : public OutputDriver {
 public:
  float *target = nullptr;
  int width = 0, height = 0;
  bool written = false;

  void write_render_tile(const Tile &tile) override
  {
    if (!target || !(tile.size == tile.full_size) || tile.size.x != width || tile.size.y != height)
    {
      return;
    }
    vector<float> pixels(size_t(width) * height * 4);
    if (!tile.get_pass_pixels("combined", 4, pixels.data())) {
      return;
    }
    const size_t row = size_t(width) * 4;
    for (int y = 0; y < height; y++) {
      memcpy(target + row * y, pixels.data() + row * (height - 1 - y), row * sizeof(float));
    }
    written = true;
  }
};

struct ArCtx {
  unique_ptr<Session> session;
  Scene *scene = nullptr;
  MemoryDriver *driver = nullptr;
  SessionParams params;
  std::string device_name;
  bool optix = false;
  ArCamera camera{};
  int next_id = 1;
  std::map<int, Shader *> materials;
  std::map<int, Mesh *> meshes;
  std::map<int, Object *> objects;
  std::map<int, Object *> lights;
  Object *background_object = nullptr;
  Shader *background_shader = nullptr;
  Shader *light_shader = nullptr;
};

template<typename T> static T *get(std::map<int, T *> &map, const int id, const char *what)
{
  const auto it = map.find(id);
  if (it == map.end()) {
    fail(std::string("unknown ") + what + " id " + std::to_string(id));
  }
  return it->second;
}

static Transform to_transform(const float t[12])
{
  return make_transform(
      t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7], t[8], t[9], t[10], t[11]);
}

static void set_shader(Geometry *geom, Shader *shader)
{
  array<Node *> used;
  used.push_back_slow(shader);
  geom->set_used_shaders(used);
}

/* ---------------------------------------------------------------- materials */

static const char *uv_name(const int index)
{
  return index == 0 ? "UVMap" : "UVMap.001";
}

static ShaderOutput *math(
    ShaderGraph *g, const NodeMathType type, ShaderOutput *a, const float b, const float c = 0.0f)
{
  MathNode *node = g->create_node<MathNode>();
  node->set_math_type(type);
  node->set_value2(b);
  node->set_value3(c);
  g->connect(a, node->input("Value1"));
  return node->output("Value");
}

static ShaderOutput *wrap(ShaderGraph *g, ShaderOutput *v, const int mode)
{
  switch (mode) {
    case 0:
      return math(g, NODE_MATH_WRAP, v, 0.0f, 1.0f);
    case 2:
      return math(g, NODE_MATH_PINGPONG, v, 1.0f);
    default:
      return v;
  }
}

static ImageTextureNode *texture(ShaderGraph *g, const ArTex &t)
{
  if (!t.path) {
    return nullptr;
  }
  ImageTextureNode *image = g->create_node<ImageTextureNode>();
  image->set_filename(ustring(t.path));
  image->set_colorspace(t.srgb ? u_colorspace_srgb : u_colorspace_data);
  image->set_alpha_type(IMAGE_ALPHA_UNASSOCIATED);
  image->set_interpolation(t.nearest ? INTERPOLATION_CLOSEST : INTERPOLATION_LINEAR);

  const bool mixed = t.wrap_s != t.wrap_t;
  const ExtensionType extension[3] = {EXTENSION_REPEAT, EXTENSION_EXTEND, EXTENSION_MIRROR};
  image->set_extension(mixed ? EXTENSION_EXTEND : extension[t.wrap_s]);

  if (t.uv != 0 || t.has_xform || mixed) {
    UVMapNode *uv = g->create_node<UVMapNode>();
    uv->set_attribute(ustring(uv_name(t.uv)));
    ShaderOutput *vector = uv->output("UV");
    if (t.has_xform) {
      MappingNode *mapping = g->create_node<MappingNode>();
      mapping->set_mapping_type(NODE_MAPPING_TYPE_POINT);
      mapping->set_location(make_float3(t.loc[0], t.loc[1], 0.0f));
      mapping->set_rotation(make_float3(0.0f, 0.0f, t.rot));
      mapping->set_scale(make_float3(t.scale[0], t.scale[1], 1.0f));
      g->connect(vector, mapping->input("Vector"));
      vector = mapping->output("Vector");
    }
    if (mixed) {
      SeparateXYZNode *separate = g->create_node<SeparateXYZNode>();
      CombineXYZNode *combine = g->create_node<CombineXYZNode>();
      g->connect(vector, separate->input("Vector"));
      g->connect(wrap(g, separate->output("X"), t.wrap_s), combine->input("X"));
      g->connect(wrap(g, separate->output("Y"), t.wrap_t), combine->input("Y"));
      vector = combine->output("Vector");
    }
    g->connect(vector, image->input("Vector"));
  }
  return image;
}

static void color_input(ShaderGraph *g, ShaderNode *bsdf, const char *socket, const float *factor, ShaderNode *image)
{
  if (!image) {
    return;
  }
  ShaderOutput *color = image->output("Color");
  if (factor[0] != 1.0f || factor[1] != 1.0f || factor[2] != 1.0f) {
    MixColorNode *mix = g->create_node<MixColorNode>();
    mix->set_blend_type(NODE_MIX_MUL);
    mix->set_fac(1.0f);
    mix->set_b(make_float3(factor[0], factor[1], factor[2]));
    g->connect(color, mix->input("A"));
    color = mix->output("Result");
  }
  g->connect(color, bsdf->input(socket));
}

/* channel: 0 red, 1 green, 2 blue, 3 alpha */
static void scalar_input(
    ShaderGraph *g, ShaderNode *bsdf, const char *socket, const float factor, ShaderNode *image, const int channel)
{
  if (!image) {
    return;
  }
  ShaderOutput *value;
  if (channel == 3) {
    value = image->output("Alpha");
  }
  else {
    SeparateColorNode *separate = g->create_node<SeparateColorNode>();
    separate->set_color_type(NODE_COMBSEP_COLOR_RGB);
    g->connect(image->output("Color"), separate->input("Color"));
    const char *names[3] = {"Red", "Green", "Blue"};
    value = separate->output(names[channel]);
  }
  if (factor != 1.0f) {
    value = math(g, NODE_MATH_MULTIPLY, value, factor);
  }
  g->connect(value, bsdf->input(socket));
}

static void normal_input(ShaderGraph *g, ShaderNode *bsdf, const char *socket, const float strength, const ArTex &tex)
{
  ImageTextureNode *image = texture(g, tex);
  if (!image) {
    return;
  }
  NormalMapNode *map = g->create_node<NormalMapNode>();
  map->set_space(NODE_NORMAL_MAP_TANGENT);
  map->set_attribute(ustring(uv_name(tex.uv)));
  map->set_strength(strength);
  g->connect(image->output("Color"), map->input("Color"));
  g->connect(map->output("Normal"), bsdf->input(socket));
}

static unique_ptr<ShaderGraph> material_graph(const ArMaterial &m)
{
  unique_ptr<ShaderGraph> graph = make_unique<ShaderGraph>();
  ShaderGraph *g = graph.get();
  PrincipledBsdfNode *b = g->create_node<PrincipledBsdfNode>();
  b->set_base_color(make_float3(m.base[0], m.base[1], m.base[2]));
  b->set_metallic(m.metallic);
  b->set_roughness(m.roughness);
  b->set_ior(m.ior);
  b->set_specular_ior_level(0.5f * m.specular);
  b->set_specular_tint(make_float3(m.specular_tint[0], m.specular_tint[1], m.specular_tint[2]));
  b->set_transmission_weight(m.transmission);
  b->set_coat_weight(m.coat);
  b->set_coat_roughness(m.coat_roughness);
  b->set_emission_color(make_float3(m.emission[0], m.emission[1], m.emission[2]));
  b->set_emission_strength(m.emission_strength);
  b->set_alpha(m.alpha_mode == 0 ? 1.0f :
               m.alpha_mode == 1 ? (m.base[3] >= m.alpha_cutoff ? 1.0f : 0.0f) :
                                   m.base[3]);

  ImageTextureNode *base = texture(g, m.base_tex);
  color_input(g, b, "Base Color", m.base, base);
  if (base && m.alpha_mode != 0) {
    ShaderOutput *alpha = base->output("Alpha");
    if (m.base[3] != 1.0f) {
      alpha = math(g, NODE_MATH_MULTIPLY, alpha, m.base[3]);
    }
    if (m.alpha_mode == 1) {
      /* alpha >= cutoff, written as 1 - (alpha < cutoff). */
      ShaderOutput *below = math(g, NODE_MATH_LESS_THAN, alpha, m.alpha_cutoff);
      MathNode *invert = g->create_node<MathNode>();
      invert->set_math_type(NODE_MATH_SUBTRACT);
      invert->set_value1(1.0f);
      g->connect(below, invert->input("Value2"));
      alpha = invert->output("Value");
    }
    g->connect(alpha, b->input("Alpha"));
  }
  ImageTextureNode *mr = texture(g, m.mr_tex);
  scalar_input(g, b, "Metallic", m.metallic, m.metallic != 0.0f ? mr : nullptr, 2);
  scalar_input(g, b, "Roughness", m.roughness, mr, 1);
  color_input(g, b, "Emission Color", m.emission, texture(g, m.emission_tex));
  scalar_input(g, b, "Transmission Weight", m.transmission, texture(g, m.transmission_tex), 0);
  scalar_input(g, b, "Coat Weight", m.coat, texture(g, m.coat_tex), 0);
  scalar_input(g, b, "Coat Roughness", m.coat_roughness, texture(g, m.coat_roughness_tex), 1);
  scalar_input(g, b, "Specular IOR Level", 0.5f * m.specular, texture(g, m.specular_tex), 3);
  color_input(g, b, "Specular Tint", m.specular_tint, texture(g, m.specular_tint_tex));
  normal_input(g, b, "Normal", m.normal_scale, m.normal_tex);
  normal_input(g, b, "Coat Normal", m.coat_normal_scale, m.coat_normal_tex);

  g->connect(b->output("BSDF"), g->output()->input("Surface"));
  return graph;
}

/* ---------------------------------------------------------------- API */

int32_t ar_abi_version(void)
{
  return AR_ABI_VERSION;
}

const char *ar_error(void)
{
  return g_error.c_str();
}

/* Writes module offsets of the crashing stack to the log; scripts/crash.py names them. */
static LONG WINAPI log_crash(EXCEPTION_POINTERS *e)
{
  void *frames[40];
  const int count = CaptureStackBackTrace(0, 40, frames, nullptr);
  fprintf(stderr, "crash %08lx at", e->ExceptionRecord->ExceptionCode);
  for (int i = -1; i < count; i++) {
    void *address = i < 0 ? e->ExceptionRecord->ExceptionAddress : frames[i];
    HMODULE module = nullptr;
    char name[MAX_PATH] = "?";
    GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                           GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                       static_cast<const char *>(address),
                       &module);
    GetModuleFileNameA(module, name, MAX_PATH);
    const char *base = strrchr(name, '\\');
    fprintf(stderr, " %s+%zx", base ? base + 1 : name, size_t(address) - size_t(module));
  }
  fputc('\n', stderr);
  fflush(stderr);
  return EXCEPTION_CONTINUE_SEARCH;
}

int32_t ar_create(const char *kernel_dir, const char *cache_dir, ArCtx **out)
{
  return guard([&] {
    SetUnhandledExceptionFilter(log_crash);
    path_init(kernel_dir, cache_dir);
    char value[32] = {};
    const DWORD len = GetEnvironmentVariableA("AGENT_RENDER_DEVICE", value, sizeof(value));
    const std::string mode = len >= sizeof(value) ? "invalid" : len ? value : "auto";
    if (mode != "auto" && mode != "optix" && mode != "cuda" && mode != "cpu") {
      fail("AGENT_RENDER_DEVICE must be auto, optix, cuda or cpu");
    }
    vector<DeviceInfo> devices;
    if (mode == "auto" || mode == "optix") {
      devices = Device::available_devices(DEVICE_MASK_OPTIX);
    }
    const bool optix = !devices.empty();
    if (!optix && (mode == "auto" || mode == "cuda")) {
      devices = Device::available_devices(DEVICE_MASK_CUDA);
    }
    if (devices.empty() && (mode == "auto" || mode == "cpu")) {
      devices = Device::available_devices(DEVICE_MASK_CPU);
    }
    if (devices.empty()) {
      fail("no device for " + mode + ". Check the NVIDIA driver or set AGENT_RENDER_DEVICE=cpu and restart");
    }
    unique_ptr<ArCtx> c = make_unique<ArCtx>();
    c->optix = optix;
    c->device_name = std::string(Device::string_from_type(devices[0].type)) + " " +
                     devices[0].description;
    c->params.device = devices[0];
    c->params.denoise_device = devices[0];
    c->params.background = true;
    c->params.headless = true;
    c->params.use_auto_tile = false;
    c->params.use_resolution_divider = false;

    SceneParams scene_params;
    scene_params.shadingsystem = SHADINGSYSTEM_SVM;
    scene_params.bvh_type = BVH_TYPE_DYNAMIC; /* Objects stay movable between renders. */
    scene_params.background = false;          /* Keep scene data for the next edit. */
    scene_params.use_texture_cache = false;

    c->session = make_unique<Session>(c->params, scene_params);
    if (c->session->device->have_error()) {
      fail(c->session->device->error_message());
    }
    c->scene = c->session->scene.get();
    unique_ptr<MemoryDriver> driver = make_unique<MemoryDriver>();
    c->driver = driver.get();
    c->session->set_output_driver(std::move(driver));

    Pass *pass = c->scene->create_node<Pass>();
    pass->set_name(ustring("combined"));
    pass->set_type(PASS_COMBINED);
    pass->set_mode(PassMode::DENOISED);

    c->scene->film->set_filter_type(FILTER_BLACKMAN_HARRIS);
    c->scene->film->set_filter_width(1.5f);
    *out = c.release();
  });
}

const char *ar_device(ArCtx *c)
{
  return c->device_name.c_str();
}

void ar_destroy(ArCtx *c)
{
  guard([&] { delete c; });
}

int32_t ar_material(ArCtx *c, const ArMaterial *m, int32_t *id)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    Shader *shader;
    if (*id < 0) {
      shader = c->scene->create_node<Shader>();
      *id = c->next_id++;
      c->materials[*id] = shader;
    }
    else {
      shader = get(c->materials, *id, "material");
    }
    shader->set_graph(material_graph(*m));
    shader->tag_update(c->scene);
  });
}

int32_t ar_mesh(ArCtx *c, const ArMesh *in, const int32_t material, int32_t *id)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    Shader *shader = get(c->materials, material, "material");
    for (size_t i = 0; i < size_t(in->triangle_count) * 3; i++) {
      if (in->indices[i] >= in->vertex_count) {
        fail("triangle index out of range");
      }
    }
    Mesh *mesh = c->scene->create_node<Mesh>();
    set_shader(mesh, shader);
    mesh->resize_mesh(in->vertex_count, in->triangle_count);
    packed_float3 *P = mesh->get_position_for_write();
    for (size_t i = 0; i < in->vertex_count; i++) {
      P[i] = make_float3(in->positions[i * 3], in->positions[i * 3 + 1], in->positions[i * 3 + 2]);
    }
    int *triangles = mesh->get_triangles().data();
    for (size_t i = 0; i < size_t(in->triangle_count) * 3; i++) {
      triangles[i] = int(in->indices[i]);
    }
    std::ranges::fill(mesh->get_smooth(), in->normals != nullptr);
    std::ranges::fill(mesh->get_shader(), 0);
    mesh->tag_triangles_modified();
    mesh->tag_shader_modified();
    mesh->tag_smooth_modified();

    if (in->normals) {
      packed_normal *N =
          mesh->attributes.add(ATTR_STD_VERTEX_NORMAL)->data_for_write<packed_normal>();
      for (size_t i = 0; i < in->vertex_count; i++) {
        N[i] = packed_normal(safe_normalize(
            make_float3(in->normals[i * 3], in->normals[i * 3 + 1], in->normals[i * 3 + 2])));
      }
    }
    for (int layer = 0; layer < 2; layer++) {
      if (!in->uv[layer]) {
        continue;
      }
      Attribute *attr = layer == 0 ?
                            mesh->attributes.add(ATTR_STD_UV, ustring(uv_name(0))) :
                            mesh->attributes.add(
                                ustring(uv_name(1)), TypeFloat2, ATTR_ELEMENT_CORNER);
      float2 *uv = attr->data_for_write<float2>();
      for (size_t i = 0; i < size_t(in->triangle_count) * 3; i++) {
        const float *v = in->uv[layer] + size_t(in->indices[i]) * 2;
        uv[i] = make_float2(v[0], v[1]);
      }
    }
    mesh->tag_update(c->scene, true);
    *id = c->next_id++;
    c->meshes[*id] = mesh;
  });
}

int32_t ar_mesh_material(ArCtx *c, const int32_t mesh_id, const int32_t material)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    Mesh *mesh = get(c->meshes, mesh_id, "mesh");
    Shader *shader = get(c->materials, material, "material");
    set_shader(mesh, shader);
    /* A new material may need attributes (tangents) the mesh does not have yet. */
    mesh->tag_update(c->scene, true);
    shader->tag_update(c->scene);
  });
}

int32_t ar_mesh_remove(ArCtx *c, const int32_t id)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    c->scene->delete_node<Mesh>(get(c->meshes, id, "mesh"));
    c->meshes.erase(id);
  });
}

static Object *place(ArCtx *c, std::map<int, Object *> &map, int32_t *id, const char *what, const uint seed)
{
  if (*id >= 0) {
    return get(map, *id, what);
  }
  Object *object = c->scene->create_node<Object>();
  *id = c->next_id++;
  object->set_random_id(hash_uint2(seed, *id));
  map[*id] = object;
  return object;
}

int32_t ar_object(ArCtx *c, const int32_t mesh, const float tfm[12], const int32_t visible, int32_t *id)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    Mesh *geometry = get(c->meshes, mesh, "mesh");
    Object *object = place(c, c->objects, id, "object", 1);
    object->set_geometry(geometry);
    object->set_tfm(to_transform(tfm));
    object->set_visibility(visible ? PATH_RAY_VISIBILITY_ALL : 0);
    object->set_shadow_terminator_geometry_offset(0.1f);
    object->tag_update(c->scene);
  });
}

int32_t ar_object_remove(ArCtx *c, const int32_t id)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    c->scene->delete_node(get(c->objects, id, "object"));
    c->objects.erase(id);
  });
}

int32_t ar_light(ArCtx *c, const ArLight *in, const float tfm[12], const int32_t visible, int32_t *id)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    const bool create = *id < 0;
    Object *object = place(c, c->lights, id, "light", 2);
    if (create) {
      Light *light = in->type == 0 ? static_cast<Light *>(c->scene->create_node<PointLight>()) :
                     in->type == 1 ? static_cast<Light *>(c->scene->create_node<SpotLight>()) :
                     in->type == 2 ? static_cast<Light *>(c->scene->create_node<SunLight>()) :
                                     static_cast<Light *>(c->scene->create_node<AreaLight>());
      if (!c->light_shader) {
        /* Scene::default_light has zero strength. */
        unique_ptr<ShaderGraph> graph = make_unique<ShaderGraph>();
        EmissionNode *node = graph->create_node<EmissionNode>();
        node->set_color(one_float3());
        node->set_strength(1.0f);
        graph->connect(node->output("Emission"), graph->output()->input("Surface"));
        c->light_shader = c->scene->create_node<Shader>();
        c->light_shader->set_graph(std::move(graph));
        c->light_shader->tag_update(c->scene);
      }
      set_shader(light, c->light_shader);
      light->set_use_mis(true);
      object->set_geometry(light);
    }
    Light *light = static_cast<Light *>(object->get_geometry());
    light->set_strength(make_float3(in->strength[0], in->strength[1], in->strength[2]));
    light->set_is_enabled(visible != 0);
    if (in->type == 0 || in->type == 1) {
      static_cast<PointLight *>(light)->set_radius(in->radius);
    }
    if (in->type == 1) {
      static_cast<SpotLight *>(light)->set_angle(in->spot_angle);
      static_cast<SpotLight *>(light)->set_smooth(in->spot_smooth);
    }
    else if (in->type == 2) {
      static_cast<SunLight *>(light)->set_angle(in->sun_angle);
    }
    else if (in->type == 3) {
      static_cast<AreaLight *>(light)->set_sizeu(in->size[0]);
      static_cast<AreaLight *>(light)->set_sizev(in->size[1]);
    }
    object->set_tfm(to_transform(tfm));
    object->set_visibility(PATH_RAY_VISIBILITY_ALL &
                           ~(in->camera_visible ? 0 : PATH_RAY_VISIBILITY_CAMERA));
    light->tag_update(c->scene);
    object->tag_update(c->scene);
  });
}

int32_t ar_light_remove(ArCtx *c, const int32_t id)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    Object *object = get(c->lights, id, "light");
    Light *light = static_cast<Light *>(object->get_geometry());
    c->scene->delete_node(object);
    c->scene->delete_node(light);
    c->lights.erase(id);
  });
}

int32_t ar_camera(ArCtx *c, const ArCamera *in)
{
  return guard([&] { c->camera = *in; });
}

int32_t ar_background(ArCtx *c, const float color[3], const float strength)
{
  return guard([&] {
    const thread_scoped_lock lock(c->scene->mutex);
    if (!c->background_shader) {
      c->background_shader = c->scene->create_node<Shader>();
      BackgroundLight *light = c->scene->create_node<BackgroundLight>();
      set_shader(light, c->background_shader);
      light->set_use_mis(true);
      c->background_object = c->scene->create_node<Object>();
      c->background_object->set_geometry(light);
      c->scene->background->set_shader(c->background_shader);
    }
    unique_ptr<ShaderGraph> graph = make_unique<ShaderGraph>();
    BackgroundNode *node = graph->create_node<BackgroundNode>();
    node->set_color(make_float3(color[0], color[1], color[2]));
    node->set_strength(strength);
    graph->connect(node->output("Background"), graph->output()->input("Surface"));
    c->background_shader->set_graph(std::move(graph));
    c->background_shader->tag_update(c->scene);
    c->scene->background->tag_update(c->scene);
    static_cast<Light *>(c->background_object->get_geometry())->tag_update(c->scene);
  });
}

static void apply_camera(ArCtx *c, const int width, const int height)
{
  Camera *cam = c->scene->camera;
  const ArCamera &in = c->camera;
  cam->set_full_width(width);
  cam->set_full_height(height);
  cam->set_camera_type(in.ortho ? CAMERA_ORTHOGRAPHIC : CAMERA_PERSPECTIVE);
  cam->set_matrix(to_transform(in.tfm) * transform_scale(1.0f, 1.0f, -1.0f));
  cam->set_fov(in.yfov);
  cam->set_nearclip(in.znear);
  cam->set_farclip(in.zfar);
  cam->set_aperturesize(in.aperture_radius);
  cam->set_focaldistance(in.focus_distance);
  /* The field of view is vertical, for landscape and portrait alike. */
  const float half = in.ortho ? in.ymag : 1.0f;
  const float aspect = float(width) / float(height);
  cam->set_viewplane_left(-half * aspect);
  cam->set_viewplane_right(half * aspect);
  cam->set_viewplane_bottom(-half);
  cam->set_viewplane_top(half);
  if (cam->is_modified()) {
    cam->need_flags_update = true;
    cam->need_device_update = true;
  }
}

int32_t ar_render(ArCtx *c, const ArRender *r, float *rgba, int32_t *samples_done)
{
  return guard([&] {
    if (r->width < 1 || r->height < 1 || r->samples < 1) {
      fail("width, height and samples must be positive");
    }
    {
      const thread_scoped_lock lock(c->scene->mutex);
      apply_camera(c, r->width, r->height);
      Background *bg = c->scene->background;
      bg->set_transparent(r->transparent != 0);
      if (bg->is_modified()) {
        bg->tag_update(c->scene);
      }
      Integrator *in = c->scene->integrator;
      in->set_max_bounce(r->max_bounces);
      in->set_max_diffuse_bounce(r->diffuse_bounces);
      in->set_max_glossy_bounce(r->glossy_bounces);
      in->set_max_transmission_bounce(r->transmission_bounces);
      in->set_max_volume_bounce(0);
      in->set_transparent_max_bounce(r->transparent_bounces);
      in->set_sample_clamp_indirect(10.0f);
      in->set_light_sampling_threshold(0.01f);
      in->set_filter_glossy(1.0f);
      in->set_seed(r->seed);
      in->set_use_adaptive_sampling(r->adaptive != 0);
      in->set_adaptive_threshold(r->threshold);
      in->set_use_denoise(r->denoise != 0);
      in->set_denoiser_type(c->optix ? DENOISER_OPTIX : DENOISER_OPENIMAGEDENOISE);
      if (in->is_modified()) {
        in->tag_update(c->scene, Integrator::UPDATE_ALL);
      }
    }
    c->driver->target = rgba;
    c->driver->width = r->width;
    c->driver->height = r->height;
    c->driver->written = false;

    BufferParams buffer;
    buffer.width = buffer.full_width = buffer.window_width = r->width;
    buffer.height = buffer.full_height = buffer.window_height = r->height;
    c->params.samples = r->samples;
    c->session->progress.reset();
    c->session->reset(c->params, buffer);
    c->session->start();
    c->session->wait();
    c->driver->target = nullptr;
    if (samples_done) {
      *samples_done = c->session->progress.get_current_sample();
    }
    if (c->session->progress.get_error()) {
      fail(c->session->progress.get_error_message());
    }
    if (c->session->device->have_error()) {
      fail(c->session->device->error_message());
    }
    if (!c->driver->written) {
      fail("render finished without producing pixels");
    }
  });
}

int32_t ar_ocio(const char *config_path,
                const char *view,
                const char *look,
                const float exposure,
                float *rgba,
                const int32_t width,
                const int32_t height)
{
  namespace OCIO = OCIO_NAMESPACE;
  return guard([&] {
    static std::string cached_path;
    static OCIO::ConstConfigRcPtr config;
    if (!config || cached_path != config_path) {
      config = OCIO::Config::CreateFromFile(config_path);
      cached_path = config_path;
    }
    OCIO::GroupTransformRcPtr group = OCIO::GroupTransform::Create();
    const double gain = exp2(double(exposure));
    const double scale[4] = {gain, gain, gain, 1.0};
    double matrix[16], offset[4];
    OCIO::MatrixTransform::Scale(matrix, offset, scale);
    OCIO::MatrixTransformRcPtr exposure_transform = OCIO::MatrixTransform::Create();
    exposure_transform->setMatrix(matrix);
    group->appendTransform(exposure_transform);

    const char *source = OCIO::ROLE_SCENE_LINEAR;
    if (look && look[0]) {
      const char *looks_output = OCIO::LookTransform::GetLooksResultColorSpace(
          config, config->getCurrentContext(), look);
      OCIO::LookTransformRcPtr transform = OCIO::LookTransform::Create();
      transform->setSrc(source);
      transform->setDst(looks_output && looks_output[0] ? looks_output : source);
      transform->setLooks(look);
      group->appendTransform(transform);
      if (looks_output && looks_output[0]) {
        source = looks_output;
      }
    }
    OCIO::DisplayViewTransformRcPtr display = OCIO::DisplayViewTransform::Create();
    display->setSrc(source);
    display->setDisplay(config->getDefaultDisplay());
    display->setView(view);
    display->setLooksBypass(look && look[0]);
    group->appendTransform(display);

    OCIO::ConstCPUProcessorRcPtr cpu = config->getProcessor(group)->getDefaultCPUProcessor();
    OCIO::PackedImageDesc image(rgba, width, height, 4);
    cpu->apply(image);
  });
}
