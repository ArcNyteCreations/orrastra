// SPDX-License-Identifier: GPL-3.0-or-later
// Glass that bends each color of light a little otherwise. A path carries red, green and blue together until it goes through such a surface.
// There it becomes light of one wavelength, and stays so: a path for each color would be three times the work, and only three colors.
module rainbow;

// Pieces of white light that are as likely as each other, from violet to red: the color of each and its wavelength in nanometers. In the mean
// they are white. From the observer of 1931 (Wyman and others, 2013); what no screen can show has as much white in it as it takes.
static const float4 RAINBOW[] = {
    { 0.4972, 0.0000, 2.4954, 405.0 }, { 0.4972, 0.0000, 2.4954, 425.5 }, { 0.4732, 0.0000, 2.5193, 433.6 },
    { 0.5107, 0.0000, 2.4820, 440.0 }, { 0.4519, 0.0000, 2.5405, 446.2 }, { 0.3377, 0.0000, 2.6542, 452.6 },
    { 0.1247, 0.0000, 2.8661, 459.8 }, { 0.0000, 0.2644, 2.7271, 468.5 }, { 0.0000, 0.7604, 2.2335, 477.8 },
    { 0.0000, 1.3052, 1.6914, 487.4 }, { 0.0000, 1.6572, 1.3410, 496.1 }, { 0.0000, 1.8595, 1.1398, 503.6 },
    { 0.0000, 1.9900, 1.0100, 510.1 }, { 0.0000, 2.0823, 0.9181, 515.9 }, { 0.0000, 2.1557, 0.8450, 521.2 },
    { 0.0000, 2.2248, 0.7762, 526.3 }, { 0.0000, 2.3060, 0.6955, 531.5 }, { 0.0000, 2.4235, 0.5786, 537.1 },
    { 0.0000, 2.6419, 0.3612, 543.6 }, { 0.2446, 2.7603, 0.0000, 552.3 }, { 0.8509, 2.1540, 0.0000, 560.9 },
    { 1.3203, 1.6846, 0.0000, 568.6 }, { 1.7010, 1.3039, 0.0000, 575.6 }, { 2.0235, 0.9815, 0.0000, 582.3 },
    { 2.3025, 0.7024, 0.0000, 588.8 }, { 2.5487, 0.4563, 0.0000, 595.3 }, { 2.7691, 0.2359, 0.0000, 601.9 },
    { 2.9547, 0.0503, 0.0000, 608.7 }, { 2.9127, 0.0000, 0.0918, 616.0 }, { 2.8268, 0.0000, 0.1774, 623.6 },
    { 2.7738, 0.0000, 0.2301, 632.4 }, { 2.7516, 0.0000, 0.2521, 644.5 }, { 2.7516, 0.0000, 0.2521, 690.0 },
};
static const uint PIECES_OF_IT = 32;
static const float FINE = 80.0; // steps of a nanometer, in 16 bits

// Of white light for `u`, 0 to 1. Returns its color.
public float3 one_wave(float u, out uint wave)
{
    float at = u * PIECES_OF_IT;
    uint k = min(uint(at), PIECES_OF_IT - 1);
    float4 one = lerp(RAINBOW[k], RAINBOW[k + 1], at - k);
    wave = uint(one.w * FINE + 0.5);
    return one.xyz;
}

// By how much the IOR of something that `splits` light (`Clear::splits`) is another for this wave than the one it is told with.
public float more_for(uint wave, float splits)
{
    float long_ = wave / (1000.0 * FINE);
    return splits * (1.0 / (long_ * long_) - 1.0 / (0.5876 * 0.5876));
}
