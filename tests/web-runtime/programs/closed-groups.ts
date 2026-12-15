// Every layout, tree, style, animation and navigation name the closed-DOM proof admits.
import {
    App, VStack, Text, Button, TextField, ImageFile,
    VStackWithInsets, HStackWithInsets, LazyVStack, lazyvstackUpdate,
    lazyvstackSetRowHeight, lazyvstackSetScrollEndCallback, widgetSetHeight,
    NavStack, navstackPush, navstackPop, SplitView, splitViewAddChild,
    widgetAddChild, widgetAddChildAt, widgetRemoveChild, widgetReorderChild, widgetClearChildren,
    widgetAddOverlay, widgetSetOverlayFrame, widgetMatchParentWidth, widgetMatchParentHeight,
    widgetSetHugging, stackSetAlignment, stackSetDistribution, stackSetDetachesHidden,
    widgetAnimateOpacity, widgetAnimatePosition, widgetSetAccessibilityLabel,
    widgetSetAccessibilityRole, widgetSetAccessibilityValue, widgetSetAccessibilityHint,
    widgetSetAccessibilityHidden, widgetSetAccessibilityIdentifier, accessibilityAnnounce,
    textSetSelectable, textSetWraps, textSetLetterSpacing, textSetLineHeight, textSetNumberOfLines,
    textSetTextAlignment, textfieldSetBorderless, textfieldSetBackgroundColor, textfieldSetTextColor,
    textfieldSetFontSize, buttonSetTitle, buttonSetTextColor, buttonSetContentTintColor, buttonSetImage,
    buttonSetImagePosition, 
    imageSetSize, imageSetTint,
} from "perry/ui";
const label = Text("Mounted");
const field = TextField("Note", (v: string) => {});
const image = ImageFile("missing.png");
const list = VStackWithInsets(2, 1, 2, 3, 4);
const row = HStackWithInsets(2, 1, 2, 3, 4);
const nav = NavStack();
const split = SplitView();
const lazy = LazyVStack(1, (i: number) => Text(`lazy ${i}`));
lazyvstackSetRowHeight(lazy, 20);
lazyvstackSetScrollEndCallback(lazy, () => {}, 1);
widgetSetHeight(lazy, 60);
widgetAddChild(list, label);
widgetAddChildAt(list, field, 0);
widgetReorderChild(list, 0, 1);
widgetRemoveChild(list, field);
widgetClearChildren(row);
widgetAddOverlay(list, image);
widgetSetOverlayFrame(image, 0, 0, 1, 1);
widgetMatchParentWidth(label);
widgetMatchParentHeight(label);
widgetSetHugging(label, 750);
stackSetAlignment(list, 9);
stackSetDistribution(list, 0);
stackSetDetachesHidden(list, 1);
splitViewAddChild(split, row);
widgetAnimateOpacity(label, 1, 0.1);
widgetAnimatePosition(label, 0, 0, 0.1);
widgetSetAccessibilityLabel(label, "mounted");
widgetSetAccessibilityRole(label, "link");
widgetSetAccessibilityValue(label, "3 of 5");
widgetSetAccessibilityHint(label, "Opens the page");
widgetSetAccessibilityIdentifier(label, "go-label");
widgetSetAccessibilityHidden(label, 0);
accessibilityAnnounce("Mounted");
textSetSelectable(label, 1);
textSetWraps(label, 1);
textSetLetterSpacing(label, 0);
textSetLineHeight(label, 1);
textSetNumberOfLines(label, 0);
textSetTextAlignment(label, 0);
textfieldSetBorderless(field, 1);
textfieldSetBackgroundColor(field, 1, 1, 1, 1);
textfieldSetTextColor(field, 0, 0, 0, 1);
textfieldSetFontSize(field, 12);
imageSetSize(image, 1, 1);
imageSetTint(image, 0, 0, 0, 1);
const go = Button("Go", () => {
    navstackPush(nav, Text("Pushed"), "Pushed");
    navstackPop(nav);
    lazyvstackUpdate(lazy, 2);
});
buttonSetTitle(go, "Run");
buttonSetTextColor(go, 0, 0, 0, 1);
buttonSetContentTintColor(go, 0, 0, 0, 1);
buttonSetImage(go, "star", 12);
buttonSetImagePosition(go, 1);
App({ title: "Test", body: VStack(8, [list, nav, split, lazy, go]) });
