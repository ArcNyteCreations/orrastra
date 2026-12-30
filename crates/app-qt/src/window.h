// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include "rust/cxx.h"

struct Device;

rust::String begin();
bool show(const Device &device);
void end();

void mouse(double x, double y, int button, bool down, bool moves);
void type_text(rust::Str text);
