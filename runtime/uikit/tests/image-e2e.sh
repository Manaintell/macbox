#!/usr/bin/env bash
# image-e2e.sh <shots-dir> - UIImage imageNamed: from bundle PNGs (@2x scale), UIImageView
# content modes, template tinting, images in buttons (apps/uikit_image.m). Pixel checks.
SHOTS=${1:-/tmp/uikit-shots}; . "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitImage
KILL="/Volumes/SystemRoot$APP.app/UIKitImag[e]"
e2e_kill "$KILL"
RES=$(mktemp -d); python3 "$E2E_HERE/tests/make-test-pngs.py" "$RES" >/dev/null
e2e_build "$APP" "$E2E_HERE/apps/uikit_image.m" --resource "$RES" || exit 1
e2e_launch "$APP.app" /tmp/uikit_image.log || exit 1
shot 90-image-modes
check "imageNamed:photo -> 120x80 at scale 1" 'grep -q "^IMAGE photo size 120x80 scale 1" $LOG'
check "imageNamed:icon picks icon@2x.png -> 32x32 points at scale 2" 'grep -q "^IMAGE icon size 32x32 scale 2" $LOG'
check "imageNamed: with an extension; missing name -> nil" 'grep -q "^IMAGE avatar.png size 40x40" $LOG && grep -q "^IMAGE does-not-exist nil" $LOG'
check "imageWithContentsOfFile: and imageWithData:" 'grep -q "^IMAGE contentsOfFile size 120x80" $LOG && grep -q "^IMAGE data roundtrip ok" $LOG'
check "initWithImage: sizes the view to the image (40x40) and intrinsicContentSize is the image size" 'grep -q "^FRAME avatar 260 200 40 40" $LOG && grep -q "^INTRINSIC icon view 32x32" $LOG'
check "scaleToFill: red at (60,40), blue at (180,40) (image stretched to 200x40)" 'isred "$(px 90-image-modes 60 40)" && isblue "$(px 90-image-modes 180 40)"'
check "aspectFit: letterbox grey at (305,30), image red at (260,85), blue at (350,85)" 'isgray "$(px 90-image-modes 305 30)" && isred "$(px 90-image-modes 260 85)" && isblue "$(px 90-image-modes 350 85)"'
check "aspectFill: red at (40,130), blue at (100,130), clipped: white at (125,130)" 'isred "$(px 90-image-modes 40 130)" && isblue "$(px 90-image-modes 100 130)" && iswhite "$(px 90-image-modes 125 130)"'
check "center: icon green at (180,120), yellow background at (145,85)" 'isgreen "$(px 90-image-modes 180 120)" && read -r r g b < <(rgb "$(px 90-image-modes 145 85)") && [ $r -gt 200 ] && [ $g -gt 200 ] && [ $b -lt 80 ]'
check "template image tinted purple (alpha mask) at (52,232); transparent border stays white at (22,202)" 'read -r r g b < <(rgb "$(px 90-image-modes 52 232)") && [ $r -gt 90 ] && [ $g -lt 60 ] && [ $b -gt 90 ] && iswhite "$(px 90-image-modes 22 202)"'
check "system button image drawn in the tint colour (blue) next to its title, keeping the icon alpha" 'anyof isblue 90-image-modes 110 205 60 34 && iswhite "$(px 90-image-modes 138 207)"'
check "avatar disc drawn dark grey at (280,220), transparent corner white at (262,202)" 'read -r r g b < <(rgb "$(px 90-image-modes 280 220)") && [ $((r + g + b)) -lt 300 ] && iswhite "$(px 90-image-modes 262 202)"'
check "layer.cornerRadius + masksToBounds: circular photo (corner (23,293) white, centre-left red)" 'grep -q "^LAYER corner 40 masks 1 border 3" $LOG && iswhite "$(px 90-image-modes 23 293)" && isred "$(px 90-image-modes 45 330)"'
check "layer border + cornerRadius: black border at the card edge (121,330), yellow inside, white outside the rounded corner (121,291)" 'isdark "$(px 90-image-modes 121 330)" && read -r r g b < <(rgb "$(px 90-image-modes 180 330)") && [ $r -gt 200 ] && [ $b -lt 80 ] && iswhite "$(px 90-image-modes 121 291)"'
echo "-- app log:"; grep -E "^(IMAGE|FRAME|INTRINSIC)" $LOG
echo "image e2e: $ok passed, $bad failed"
e2e_kill "$KILL"
[ $bad = 0 ]
