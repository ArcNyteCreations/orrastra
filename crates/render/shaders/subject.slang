// SPDX-License-Identifier: GPL-3.0-or-later
// All that is rendered (src/subject.rs is the other half). What a part of it is like stands in that part's own file.
module subject;
import shapes;
import records;
import light;
import smoke;

public struct Subject
{
    public Shapes shapes;
    public Materials* materials;
    public Lights* lights;
    public Air* air;             // smoke and fog: see smoke.slang. 0: there is none
};
