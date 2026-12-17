// SPDX-License-Identifier: MIT
// C interface to docling-parse (MIT, docling-project/docling-parse), so docmill
// reads text cells and renders pages with the same code as Docling's default
// PDF backend (ThreadedDoclingParseDocumentBackend). The configuration below
// is the one Docling 2.157 compiles for that backend (decode and render
// configs printed from a live run); keep it in step when the pin moves.

#include "parse.h"
#include <render/blend2d_renderer.h>

#include <cstring>
#include <optional>

namespace
{
  struct dp_doc
  {
    std::shared_ptr<pdflib::pdf_decoder<pdflib::DOCUMENT>> decoder;
    std::shared_ptr<pdflib::blend2d_font_resolver> font_resolver;
    std::shared_ptr<pdflib::blend2d_embedded_font_cache> embedded_font_cache;
  };

  struct dp_page
  {
    dp_doc* doc;
    std::shared_ptr<pdflib::pdf_decoder<pdflib::PAGE>> decoder;
  };

  char* dup(const std::string& s)
  {
    char* out = static_cast<char*>(std::malloc(s.size() + 1));
    std::memcpy(out, s.data(), s.size());
    out[s.size()] = 0;
    return out;
  }

  // ThreadedDoclingParseDocumentBackend's decode config, as the threaded
  // renderer adjusts it (font programs and pixels on, images decoded for the
  // render scale of 1.0).
  pdflib::decode_config docling_config()
  {
    pdflib::decode_config c;
    c.page_boundary = "crop_box";
    c.do_sanitization = true;
    c.do_remove_duplicate_cells = true;
    c.enforce_same_font = true;
    c.horizontal_cell_tolerance = 1.0;
    c.word_space_width_factor_for_merge = 0.33;
    c.line_space_width_factor_for_merge = 1.0;
    c.line_space_width_factor_for_merge_with_space = 0.33;
    c.max_num_lines = -1;
    c.max_num_bitmaps = -1;
    c.min_visible_clip_extent = 1e-3;
    c.keep_clips = true;
    c.do_thread_safe = true;
    c.release_native_memory_every_n_pages = 128;
    c.apply_actual_text = true;
    c.do_detect_occluded_text = true;
    c.do_char_normalization = true;
    c.keep_glyphs = false;
    c.keep_qpdf_warnings = false;
    c.keep_char_cells = true;
    c.create_word_cells = true;
    c.create_line_cells = true;
    c.keep_shapes = true;
    c.keep_bitmaps = true;
    c.extract_font_programs = true;
    c.extract_bitmap_pixels = true;
    c.bitmap_target_pixels_per_unit = 1.0;
    return c;
  }

  pdflib::render_config render_config(double scale)
  {
    pdflib::render_config r;
    r.scale = scale;
    r.canvas_width = -1;
    r.canvas_height = -1;
    return r;
  }

  nlohmann::json cells_json(pdflib::page_item<pdflib::PAGE_CELLS>& cells)
  {
    nlohmann::json out = nlohmann::json::array();
    for(std::size_t i = 0; i < cells.size(); i++)
      {
        auto& c = cells[i];
        nlohmann::json j;
        j["r"] = {c.r_x0, c.r_y0, c.r_x1, c.r_y1, c.r_x2, c.r_y2, c.r_x3, c.r_y3};
        j["text"] = c.text;
        j["font_key"] = c.font_key;
        j["font_name"] = c.font_name;
        j["widget"] = c.widget;
        j["ltr"] = c.left_to_right;
        j["rendering_mode"] = c.rendering_mode;
        if(c.has_clip_bbox)
          {
            j["clip"] = {c.clip_x0, c.clip_y0, c.clip_x1, c.clip_y1};
          }
        j["visibility"] = pdflib::to_string(c.visibility);
        out.push_back(j);
      }
    return out;
  }
}

extern "C"
{
  void dp_free(void* p) { std::free(p); }

  void dp_init(const char* resources_dir)
  {
    loguru::g_stderr_verbosity = loguru::Verbosity_FATAL;
    resource_utils::set_resources_dir(utils::filesystem::from_utf8(resources_dir));
    // As docling_threaded_base's constructor: load the standard fonts, CMaps and glyph lists.
    nlohmann::json data = nlohmann::json::object({});
    data[pdflib::pdf_resource<pdflib::PAGE_FONT>::RESOURCE_DIR_KEY] = std::string(resources_dir);
    std::unordered_map<std::string, double> timings = {};
    pdflib::pdf_resource<pdflib::PAGE_FONT>::initialise(data, timings);
  }

  void* dp_open(const char* path, char** err)
  {
    try
      {
        auto doc = new dp_doc();
        doc->decoder = std::make_shared<pdflib::pdf_decoder<pdflib::DOCUMENT>>();
        std::string filename(path);
        std::optional<std::string> password;
        if(not doc->decoder->process_document_from_file(filename, password, false))
          {
            *err = dup(doc->decoder->get_load_error_message());
            delete doc;
            return nullptr;
          }
        doc->font_resolver = std::make_shared<pdflib::blend2d_font_resolver>();
        doc->font_resolver->warm();
        doc->embedded_font_cache = std::make_shared<pdflib::blend2d_embedded_font_cache>();
        return doc;
      }
    catch(const std::exception& exc)
      {
        *err = dup(exc.what());
        return nullptr;
      }
  }

  int dp_page_count(void* doc) { return static_cast<dp_doc*>(doc)->decoder->get_number_of_pages(); }

  void dp_close(void* doc) { delete static_cast<dp_doc*>(doc); }

  // Decode page `index` (0-based) the way the threaded renderer does.
  void* dp_page_open(void* handle, int index, char** err)
  {
    auto doc = static_cast<dp_doc*>(handle);
    try
      {
        auto config = docling_config();
        auto page = doc->decoder->make_thread_safe_page_decoder(index, config.keep_qpdf_warnings);
        page->decode_page(config);
        page->create_word_cells(config);
        page->create_line_cells(config);
        return new dp_page{doc, page};
      }
    catch(const std::exception& exc)
      {
        *err = dup("Error decoding page " + std::to_string(index) + ": " + exc.what());
        return nullptr;
      }
  }

  void dp_page_close(void* page) { delete static_cast<dp_page*>(page); }

  // Page geometry, word and line cells, bitmaps, hyperlinks and shape lines, as JSON
  // (bottom-left coordinates, as the decoder gives them).
  char* dp_page_json(void* handle)
  {
    auto page = static_cast<dp_page*>(handle)->decoder;
    nlohmann::json out;
    auto& dim = page->get_page_dimension();
    out["angle"] = dim.get_angle();
    out["crop_bbox"] = dim.get_crop_bbox();
    out["media_bbox"] = dim.get_media_bbox();
    out["words"] = cells_json(page->get_word_cells());
    out["lines"] = cells_json(page->get_line_cells());
    nlohmann::json images = nlohmann::json::array();
    auto& imgs = page->get_page_images();
    for(std::size_t i = 0; i < imgs.size(); i++)
      {
        auto& im = imgs[i];
        images.push_back({{"bbox", {im.x0, im.y0, im.x1, im.y1}},
                          {"visible", {im.visible_x0, im.visible_y0, im.visible_x1, im.visible_y1}}});
      }
    out["images"] = images;
    nlohmann::json links = nlohmann::json::array();
    auto& hl = page->get_page_hyperlinks();
    for(std::size_t i = 0; i < hl.size(); i++)
      {
        auto& h = hl[i];
        links.push_back({{"bbox", {h.x0, h.y0, h.x1, h.y1}}, {"uri", h.uri}});
      }
    out["hyperlinks"] = links;
    out["shape_lines"] = page->get_shape_lines(true, true, 1e-3);
    out["shape_boxes"] = page->get_connected_shape_bounding_boxes(0.0);
    return dup(out.dump());
  }

  // Render RGBA at `scale`. shared=1 is the threaded renderer's pass (shared font
  // caches), shared=0 the plain re-render Docling uses for other scales.
  unsigned char* dp_render(void* handle, double scale, int shared, int* width, int* height)
  {
    auto p = static_cast<dp_page*>(handle);
    std::shared_ptr<std::vector<uint8_t>> canvas;
    std::array<int, 3> shape{0, 0, 4};
    if(shared)
      {
        auto freetype_cache = std::make_shared<pdflib::freetype_font_cache>();
        auto config = render_config(scale);
        auto bbox_cache = std::make_shared<pdflib::glyph_bbox_cache>(config.glyph_bbox_cache_capacity);
        pdflib::renderer<pdflib::BLEND2D> rnd(config, p->doc->font_resolver, p->doc->embedded_font_cache,
                                              freetype_cache, bbox_cache, nullptr);
        p->decoder->get_instructions().iterate_over_instructions(rnd);
        canvas = rnd.get_canvas();
        shape = rnd.get_shape();
      }
    else
      {
        pdflib::renderer<pdflib::BLEND2D> rnd(render_config(scale));
        p->decoder->get_instructions().iterate_over_instructions(rnd);
        canvas = rnd.get_canvas();
        shape = rnd.get_shape();
      }
    if(not canvas or canvas->empty())
      {
        return nullptr;
      }
    *height = shape[0];
    *width = shape[1];
    auto out = static_cast<unsigned char*>(std::malloc(canvas->size()));
    std::memcpy(out, canvas->data(), canvas->size());
    return out;
  }
}
