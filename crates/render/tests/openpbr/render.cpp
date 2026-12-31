// SPDX-License-Identifier: GPL-3.0-or-later
// Pictures of a plane with the makers' own OpenPBR (https://github.com/adobe/openpbr-bsdf, Apache-2.0), for `like_openpbr` in
// ../pictures_of_others.rs. With that and GLM beside it:
//
//     c++ -O2 -std=c++17 -pthread -I openpbr-bsdf render.cpp -o render && ./render cases.txt pictures.bin 65536
//
// It writes for each line of cases.txt 12 by 8 pixels from the top left, three half floats each. The plane, the camera and the light are
// those of ../blender/render.py.
#include <glm/glm.hpp>
#include <glm/gtc/packing.hpp>

#include "openpbr.h"

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <functional>
#include <iostream>
#include <map>
#include <sstream>
#include <string>
#include <thread>
#include <vector>

using D = glm::dvec3;

static D world(D way)
{
    double slope = 0.6 + glm::dot(way, D(0.4, -0.2, 0.3));
    double above = std::pow(std::max(glm::dot(way, glm::normalize(D(0.3, 0.6, 0.74))), 0.0), 40.0);
    double below = std::pow(std::max(glm::dot(way, glm::normalize(D(-0.2, 0.5, -0.84))), 0.0), 20.0);
    return slope * D(0.4, 0.5, 0.7) + above * D(8.0, 7.0, 5.0) + below * D(2.0, 4.0, 5.0);
}

static std::string trim(std::string s)
{
    size_t a = s.find_first_not_of(" \t"), b = s.find_last_not_of(" \t\r");
    return a == std::string::npos ? "" : s.substr(a, b - a + 1);
}

static OpenPBR_ResolvedInputs inputs_of(const std::string& told)
{
    OpenPBR_ResolvedInputs in = openpbr_make_default_resolved_inputs();
    std::stringstream all(told);
    std::string one;
    while (std::getline(all, one, ';'))
    {
        one = trim(one);
        if (one.empty()) continue;
        std::string name = one.substr(0, one.find('='));
        std::stringstream values(one.substr(one.find('=') + 1));
        std::string value;
        std::vector<float> v;
        while (std::getline(values, value, ',')) v.push_back(std::stof(value));
        vec3 color = v.size() == 3 ? vec3(v[0], v[1], v[2]) : vec3(v[0]);
#define NUMBER(n) if (name == #n) { in.n = v[0]; continue; }
#define COLOR(n) if (name == #n) { in.n = color; continue; }
        NUMBER(base_weight) COLOR(base_color) NUMBER(base_diffuse_roughness) NUMBER(base_metalness)
        NUMBER(subsurface_weight) COLOR(subsurface_color) NUMBER(subsurface_scatter_anisotropy)
        NUMBER(specular_weight) COLOR(specular_color) NUMBER(specular_roughness) NUMBER(specular_roughness_anisotropy) NUMBER(specular_ior)
        NUMBER(coat_weight) COLOR(coat_color) NUMBER(coat_roughness) NUMBER(coat_roughness_anisotropy) NUMBER(coat_ior) NUMBER(coat_darkening)
        NUMBER(fuzz_weight) COLOR(fuzz_color) NUMBER(fuzz_roughness)
        NUMBER(transmission_weight) COLOR(transmission_color)
        NUMBER(thin_film_weight) NUMBER(thin_film_thickness) NUMBER(thin_film_ior)
        NUMBER(emission_luminance) COLOR(emission_color)
        if (name == "geometry_thin_walled") { in.geometry_thin_walled = v[0] > 0.0f; continue; }
        std::cerr << name << "?\n";
        std::exit(1);
    }
    return in;
}

int main(int many, char** told)
{
    if (many < 4) return 1;
    const int W = 12, H = 8, samples = std::atoi(told[3]);
    std::ifstream cases(told[1]);
    std::ofstream out(told[2], std::ios::binary);
    for (std::string line; std::getline(cases, line);)
    {
        if (line.empty() || line[0] == '#') continue;
        size_t a = line.find('|'), b = line.find('|', a + 1);
        const OpenPBR_ResolvedInputs as_told = inputs_of(line.substr(b + 1));
        std::vector<D> picture(W * H);
        auto rows = [&](int from) {
            for (int i = from; i < W * H; i += 4)
            {
                D at(0.4, -1.0, 0.8), back = glm::normalize(at - D(0.3, 0.2, 0.0)), right = glm::normalize(D(-back.y, back.x, 0.0));
                D up = glm::cross(back, right);
                double half = std::tan(0.5), x = (2.0 * (i % W + 0.5) / W - 1.0) * half, y = (1.0 - 2.0 * (i / W + 0.5) / H) * half * H / W;
                D way = glm::normalize(x * right + y * up - back), place = at - way * (at.z / way.z);
                OpenPBR_ResolvedInputs in = as_told;
                // brushed around the middle of the plane
                vec3 t = vec3(glm::normalize(D(-place.y, place.x, 0.0))), n(0.0f, 0.0f, 1.0f);
                in.geometry_basis = OpenPBR_Basis{t, glm::cross(n, t), n};
                in.geometry_coat_basis = in.geometry_basis;
                OpenPBR_PreparedBsdf there = openpbr_prepare(in, vec3(1.0f), OpenPBR_BaseRgbWavelengths_nm, OpenPBR_VacuumIor, vec3(-way));
                D sum(0.0);
                for (int k = 0; k < samples; k++)
                {
                    auto spread = [&](double step) { double v = 0.5 + step * k; return float(std::min(v - std::floor(v), 0.99999994)); };
                    vec3 to, u(spread(0.8191725133961645), spread(0.6710436067037893), spread(0.5497004779019703));
                    OpenPBR_DiffuseSpecular weight;
                    OpenPBR_BsdfLobeType lobe;
                    float chance = 0.0f;
                    openpbr_sample(there, u, to, weight, chance, lobe);
                    if (chance > 0.0f) sum += D(openpbr_get_sum_of_diffuse_specular(weight)) * world(D(to));
                }
                picture[i] = sum / double(samples) + D(there.emission) / 1000.0;
            }
        };
        std::vector<std::thread> working;
        for (int k = 0; k < 4; k++) working.emplace_back(rows, k);
        for (auto& w : working) w.join();
        D mean(0.0);
        for (D c : picture)
        {
            mean += c / double(W * H);
            for (int k = 0; k < 3; k++)
            {
                std::uint16_t h = glm::packHalf1x16(float(c[k]));
                out.write(reinterpret_cast<const char*>(&h), 2);
            }
        }
        std::cerr << line.substr(0, a) << mean.x << " " << mean.y << " " << mean.z << "\n";
    }
}
