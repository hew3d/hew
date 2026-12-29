// GENERATED from app/src/kernelErrors.ts — do not edit; regenerate with:
//   REGENERATE_REFUSAL_COPY=1 pnpm --dir app exec vitest run src/kernelErrorsDump.test.ts

/// UI copy for a kernel error CODE, or `None` if the UI table (app/src/
/// kernelErrors.ts) has none — the caller falls back to the kernel's own
/// `Display` text for those.
pub fn ui_copy(code: &str) -> Option<&'static str> {
    Some(match code {
        "UnknownObject" => {
            "That object is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownFace" => {
            "That face is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownEdge" => {
            "That edge is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownVertex" => {
            "That point is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownSketch" => {
            "That sketch is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownRegion" => {
            "That profile is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownIsland" => {
            "That shape is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownGroup" => {
            "That group is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownComponent" => {
            "That component is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownInstance" => {
            "That component instance is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownGuide" => {
            "That guide is no longer there — the model changed since it was picked. Click it again."
        }
        "UnknownMaterial" => "That material is no longer in the palette. Pick another swatch.",
        "DegenerateFace" => "That face has no usable area. Pick a different face.",
        "ReplaceMaterialReplayStale" => {
            "Some of the faces that material swap touched have since been reshaped, so it can no longer be undone or redone on its own. Nothing was changed."
        }
        "PointOffPlane" => {
            "That point isn't on the drawing surface. Draw on the highlighted face or the ground plane."
        }
        "DegenerateSegment" => {
            "The line's two ends are the same point. Click a second, different point."
        }
        "WouldRetopologize" => {
            "Moving this point would make lines cross or merge. Move it somewhere clear, or delete and redraw the lines instead."
        }
        "MalformedRegion" => {
            "This profile's outline couldn't be traced. Redraw the shape; if it keeps failing, use Report Bug."
        }
        "RegionTouchesHole" => {
            "This shape touches another shape at a point, so it can't be pulled as one piece. Pull the shape inside it instead, or move them a hair apart."
        }
        "RegionHasNoFace" => {
            "This loop of lines has no face to push or pull. Draw over one of its lines with the Line tool to give it a face."
        }
        "DegenerateCurve" => {
            "That circle or arc is too small to keep. Drag a larger radius, or type an exact one."
        }
        "UnknownCurve" => {
            "That curve is no longer there — the model changed since it was picked. Click it again."
        }
        "CurveNotAnalytic" => {
            "This shape has no circle behind it, so there's nothing to re-build. Only a circle drawn with the Circle tool has a segment count."
        }
        "CurveNotRefacetable" => {
            "Only a whole, untouched circle can have its segment count changed — not a part-erased one, and not one other lines run into. Redraw the circle at the count you want."
        }
        "SegmentsBelowFloor" => {
            "A circle needs at least 24 segments — below that it stops being a circle and becomes a polygon. Use the Polygon tool for a coarser shape."
        }
        "SegmentsAboveCap" => {
            "That is more segments than a circle can hold. Enter a smaller count."
        }
        "RestoreConflicts" => {
            "Undo needs to put the original outline back, but newer drawing is in its way. Erase the overlapping lines and undo again."
        }
        "OffsetTooSmall" => {
            "That offset distance is too small to make a new boundary. Drag further, or type an exact distance."
        }
        "OffsetCollapsed" => {
            "The shape can't absorb that offset — its boundary would collapse, cross itself, or spike out of a sharp corner. Try a smaller distance, or soften the sharpest corner."
        }
        "SketchGestureAlreadyOpen" => {
            "The drawing tools got out of step. Press Escape and try again."
        }
        "SketchOwnerMismatch" => {
            "That drawing can't belong to this object: it doesn't lie on any of the object's faces."
        }
        "DraftAlreadyOpen" => {
            "Another drawing step is still in progress. Finish or cancel it first."
        }
        "DraftNotOpen" => "There is no drawing step in progress to finish.",
        "DraftBoundaryEdgeTouched" => {
            "A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself."
        }
        "RetraceReplayDiverged" => {
            "Hew couldn't finish that drawing on the face, and nothing was changed. If this keeps happening, use Report Bug."
        }
        "RegionNotPushable" => {
            "That shape can't be pushed or pulled: part of it is drawn on the solid's face and part is loose, so the face can't hold it. Move the drawing clear of the edge, or push/pull the neighboring pieces instead."
        }
        "RegionSliver" => {
            "That shape is too thin to push or pull — the face can't hold a sliver that small."
        }
        "OrbitDuringWalkthrough" => {
            "Dragging can’t orbit while you walk or look around. Click a face to turn, or press Esc."
        }
        "LockEndOn" => {
            "The pointer can’t set a length along this lock from here. Type one, point at something to match it, or use Orbit to change the view."
        }
        "PaintNeedsSolid" => "Only solids can be painted, not drawings. Use Push/Pull to make one.",
        "RotateStartOnAxis" => "Pick a point off the rotation axis.",
        "SameBasePoint" => "Click a second point, different from the first.",
        "SketchGestureNotOpen" => "The drawing tools got out of step. Press Escape and try again.",
        "DegenerateGuide" => {
            "The guide needs a definite direction. Drag a little further before dropping it."
        }
        "DuplicateTag" => "A tag with that name already exists. Choose a different name.",
        "InvalidTagPath" => {
            "That isn't a valid tag name — it can't be empty, and a tag can't be moved inside itself."
        }
        "UnknownScene" => "That Scene no longer exists — it may have been deleted.",
        "DuplicateSceneName" => "A Scene with that name already exists. Choose a different name.",
        "EmptySceneName" => "A Scene needs a name.",
        "InvalidSectionPlane" => {
            "That section plane isn't valid. Place it again on a face or the ground."
        }
        "DegenerateUvFrame" => {
            "That texture position isn't valid. Drag the handle further before releasing it."
        }
        "InvalidMaterialPbr" => "Metallic and roughness must each be between 0 and 100%.",
        "BadUvFrame" => {
            "That texture position couldn't be read. Press Escape and start the positioning again."
        }
        "DistanceTooSmall" => {
            "That distance is too small to build anything. Drag further, or type an exact length."
        }
        "DegenerateGeometry" => {
            "This profile can't be extruded into a valid solid. Simplify the shape and try again."
        }
        "ObjectNotSolid" => {
            "This object isn't solid, so it can't be pushed or pulled. To make it solid, select it and choose Object ▸ Make Solid…"
        }
        "WouldVanish" => {
            "Pushing that far would remove the whole object. Push a shorter distance, or delete the object instead."
        }
        "NonManifoldResult" => {
            "The walls this would create run into the object's other geometry. Try a different distance, or reshape the surrounding faces first."
        }
        "NotASubFace" => {
            "Push/Pull here needs a shape drawn on the face. Draw a closed outline on the face first."
        }
        "RadiusVanishes" => {
            "Pushing that far would shrink the curved wall to nothing. Push a shorter distance."
        }
        "WallNeighborNonPlanar" => {
            "Moving this face would bend a face that touches it out of flat, so it was refused. Adjust or simplify the touching faces first."
        }
        "TouchingHolesThrough" => {
            "Pushing all the way through here would leave walls that touch along a single line, which a solid can’t have. Push less than the full thickness."
        }
        "EmptyPath" => {
            "Follow Me needs a path. Select or click the line, curve, or face edge to follow."
        }
        "UnknownPathEdge" => {
            "That path line is no longer there — the model changed since it was picked. Click it again."
        }
        "PathBranches" => {
            "The path forks — Follow Me needs one continuous run of lines. Select a single chain with no branches."
        }
        "PathDisconnected" => "The path is in separate pieces. Select one connected run of lines.",
        "PathSegmentTooShort" => {
            "Part of the path is too short to follow. Redraw the path without tiny segments."
        }
        "ProfileNotPerpendicular" => {
            "Hew tries to stand the profile up automatically, but couldn't square it to the path here. Move the profile closer to where the sweep should start — on a drawn circle, near the rim, in line with the circle's center."
        }
        "PathDetachedFromProfile" => {
            "The path doesn't start on the profile's surface. Start the path at the profile — or, on a loop, cross the profile partway along a straight run, not at a corner."
        }
        "PathReverses" => {
            "The path doubles back on itself — or turns nearly all the way around — so there is no clean corner to turn. Remove the reversal, or soften the corner."
        }
        "PathTooTight" => {
            "The path turns tighter than the profile is wide, so the sweep would fold into itself. Use a smaller profile or gentler turns."
        }
        "ProfileTooWideForCorner" => {
            "The profile is too wide to fit inside this corner, so the sweep would run into itself. Draw the profile at a corner of the path, square to the edge it starts along, and narrower than half the shortest side."
        }
        "ProfileCrossesAxis" => {
            "This profile crosses the circle's center axis, so revolving it would lose the geometry on one side. Draw the profile entirely on one side of the axis instead."
        }
        "PartialSweepOnPole" => {
            "A partial sweep can't cut open this shape — its profile touches the turning axis, so the pole only exists in the full revolution. Sweep the whole path, or move the profile off the axis."
        }
        "SweepSelfIntersects" => {
            "Following this path would make the shape run into itself. Shorten the path or use a smaller profile."
        }
        "SweepDegenerate" => {
            "This profile can't be swept along that path into a valid solid. Simplify the profile or the path and try again."
        }
        "PathTooShort" => "The cut needs at least two points. Click a start and an end.",
        "EndpointNotOnBoundary" => {
            "A splitting line must start and end on the face's edges. Snap both ends to the face boundary."
        }
        "PointNotOnFace" => {
            "Part of the line leaves the face. Keep every point on the face being split."
        }
        "PathNotSimple" => {
            "The line crosses itself or touches the face's edge partway along. Draw a simple path from edge to edge."
        }
        "FacesNotCoplanar" => {
            "These two faces aren't in the same plane, so they can't be merged. Pick an edge whose two faces lie flat in one plane."
        }
        "BoundaryEdge" => {
            "This edge has a face on only one side — there's nothing to merge it with."
        }
        "SameFaceOnBothSides" => {
            "The same face is on both sides of this edge, so dissolving it would puncture the surface."
        }
        "SharedChainDisconnected" => {
            "These faces touch along more than one separate edge run, which merge can't dissolve yet. Merge along one shared run at a time."
        }
        "SharedChainCoversBoundary" => {
            "One face's entire boundary lies on the other, so this isn't an edge merge. Select the inner face itself and remove it instead."
        }
        "CurveClaimOffLoop" => {
            "The drawn outline and its circle disagree, so the imprint was refused. Redraw the circle; if it keeps failing, use Report Bug."
        }
        "LoopNotStrictlyInside" => {
            "The shape can't go there: it would run off the face, touch an edge or another shape at just one point, or leave a piece too small to keep. A shape being moved can't overlap another one either. Keep it on the face, and draw across or along edges instead of touching them at one point."
        }
        "LoopSelfIntersects" => {
            "The shape's outline crosses itself. Draw a simple, non-crossing outline."
        }
        "NotAnInnerFace" => {
            "Only a shape drawn fully inside a face can be removed this way. Select the imprinted inner face itself."
        }
        "NotInPlane" => {
            "A shape on a face can only move within the face's plane. Slide, turn, or scale it on the face, or delete it and draw it again where you want it."
        }
        "NestedNotFlat" => {
            "Something inside this shape has already been pushed or pulled, so the shape cannot move. Undo that push/pull or flatten it first."
        }
        "NotAChord" => {
            "Only a shape drawn on a face can be moved or deleted this way — and one that other shapes cut into pieces (or a line whose two sides also meet along another line) can be deleted but not moved. Delete it and draw it again where you want it."
        }
        "WouldCorrupt" => {
            "That edit would damage the surrounding geometry, so it was refused. Adjust the shape slightly and try again."
        }
        "OperandNotSolid" => {
            "Combining needs a solid on both sides. To make it solid, select it and choose Object ▸ Make Solid…"
        }
        "EmptyResult" => {
            "The result would be empty — the objects don't overlap that way. Check that the solids actually intersect."
        }
        "SingularTransform" => {
            "One object's placement is scaled down to nothing, so the operation can't run."
        }
        "DegenerateContact" => {
            "The result would meet itself along a single edge, so there is no clean solid to make. Nudge one object a little and try again."
        }
        "OperandFaceNotFlat" => {
            "One of these objects has a face that isn't flat enough to cut. Some imported models have them. Try the cut on a different part of the object, or export the model again from the program it came from with its faces as triangles."
        }
        "ArrangementFailed" => {
            "Hew couldn't work out a clean result where these two objects meet. Move one of them a little and try again. If it keeps happening, please send a bug report with Help ▸ Report Bug."
        }
        "ResultTooThin" => {
            "The cut passes so close to a corner or edge that it would leave a piece too thin to keep. Move one of the objects a tiny bit (a hundredth of a millimeter is enough) and try again."
        }
        "NothingRemoved" => {
            "Nothing was cut away: the solids only touch or sit apart. Check that each cutter is the shape you expect, then move it so it passes through the solid you're cutting."
        }
        "NotSolid" => {
            "Only a solid can be sliced. To make it solid, select it and choose Object ▸ Make Solid…"
        }
        "PlaneMissesSolid" => {
            "The slicing plane doesn't pass through the object. Position the cut so it goes through the solid."
        }
        "Degenerate" => {
            "The cut lines up exactly with an existing face or edge, so it wouldn't create two pieces. Move the cut slightly."
        }
        "Singular" => {
            "That would shrink the object to nothing, or move it farther away than Hew can place it. Try a smaller change."
        }
        "DegenerateAxis" => {
            "The rotation axis needs two distinct points. Pick a second point further from the first."
        }
        "DegenerateTextureFrame" => {
            "That would stretch a picture or texture on the object so far it couldn't stay on its face, so it was refused. Try a smaller stretch."
        }
        "FaceNotFlat" => {
            "That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change."
        }
        "InvalidRescaleFactor" => {
            "That resize factor isn't valid. Pick two points that aren't on top of each other and type a positive distance."
        }
        "RescaleLeavesComponentUnopenable" => {
            "At that size a nested component would be too small to open for editing. Type a longer length."
        }
        "InvalidSelection" => {
            "Sketches can't be part of a group or component. Select only objects, groups, or components."
        }
        "EmptyGroup" => "Select at least one object to group.",
        "EmptySelection" => {
            "The selection has nothing visible to transform — everything in it is hidden or empty. Unhide its contents, or select something visible."
        }
        "EmptyComponent" => "Select at least one object to turn into a component.",
        "ComponentCycle" => {
            "Placing that instance here would make a component contain itself, directly or through another component. Pick a different definition, or explode/make unique the instance that closes the loop."
        }
        "ComponentDepthExceeded" => {
            "That would nest components deeper than Hew supports. Flatten one of the levels — explode an instance, or make it unique — before placing this one."
        }
        "ComponentExpansionExceeded" => {
            "That would multiply past a million rendered component parts. Reduce how many copies the nested components repeat — explode or thin out a level — and try again."
        }
        "CannotExplodeNonUniformScale" => {
            "This instance has an unfinished sketch inside it, and its scale isn't even across all three axes, so the sketch's circles and arcs can't be baked exactly. Even out the instance's scale first, or finish (extrude) the sketch before exploding."
        }
        "DuplicateMember" => "The same object is in the selection twice. Reselect and try again.",
        "MixedParents" => {
            "Only siblings can be grouped — everything selected must be top-level, or all inside the same group. Move them to one level first."
        }
        "GroupCycle" => {
            "A group can't be moved into itself or into one of its own members. Pick a different group, or move it out to the top level."
        }
        "TooManyOccurrences" => "This model has more placed parts than Hew can list at once.",
        "InvalidFrame" => {
            "That frame is not a valid right-handed set of axes. Give three unit-length, mutually perpendicular directions."
        }
        "RebaseDuringSession" => "Finish editing the component before changing its axes.",
        "NotPlaced" => "That part is no longer in the model. Pick it again.",
        "NoPartFrame" => "That part has no faces to measure.",
        "NoGeometry" => "There is nothing in that selection to measure.",
        "BooleanNeedsTwo" => "Select at least two objects to combine.",
        "GroupedOperand" => {
            "This operation can't target an object inside a group. Ungroup it, or leave the group context, first."
        }
        "BooleanOperandHasInstance" => {
            "Combining can't consume a component instance — its geometry is shared with every copy. Explode the instance (or Make Unique, then Explode) first."
        }
        "AmbiguousHost" => {
            "This copy is made of more than one part, so there's no single part to cut. Pick the part you want to cut, then try again."
        }
        "NotWrappable" => {
            "Only an object or a group can start a set of linked copies. This is already a component, so copy it as it is."
        }
        "NotLinkable" => {
            "A component can't be turned back into linked copies. Copy one of its parts to start a new set."
        }
        "NotLinked" => {
            "This is already a component, not a set of linked copies, so there's nothing to change."
        }
        "NotIdentical" => "These aren't the same shape.",
        "LockedNode" => "Locked. Unlock it to change it.",
        "LockedNodeViaSharedShape" => {
            "This shape is also used inside a locked group. Make this copy unique to change it."
        }
        "BooleanOperandNotSolid" => {
            "Something in that selection isn't solid, so it can't be combined. To make it solid, select it and choose Object ▸ Make Solid…"
        }
        "BooleanOperandEmpty" => {
            "That selection has no solids to combine. Pick a solid object or a group of solids."
        }
        "LastDefinitionMember" => {
            "This is the component's only member — deleting it would leave every instance empty. Delete the instances instead, or add another member first."
        }
        "DefinitionNestedInDefinition" => {
            "This component is used inside another component's definition. Make that component's instances unique or explode them first, or delete the outer component."
        }
        "AmbiguousInstanceScale" => {
            "This instance is scaled unevenly across its axes, so a single typed distance can't map onto it without ambiguity. Drag to the exact size instead of typing a length."
        }
        "ObjectIsSolid" => {
            "This is already solid, so there's nothing to close. Use Push/Pull to change its shape."
        }
        "UnknownRim" => "That opening is already closed. Check the list again for what is left.",
        "RimNotPlanar" => {
            "This opening isn't flat, so one face can't close it. Mend in Model Health can fill small ones; otherwise draw faces across it by hand."
        }
        "RimSelfIntersecting" => {
            "The edge of this opening crosses itself, so one face can't close it. Draw faces across it by hand."
        }
        "CapWouldBeCoplanar" => {
            "This is a flat panel, not an open shape. Keep it as a panel, or add thickness to make it solid."
        }
        "NonManifoldRim" => {
            "The edges around this opening branch off in more than one direction, so Hew can't tell where a face goes. Fix those edges by hand first."
        }
        "CapsOverlap" => {
            "A face here would overlap another part of this object. Close all of the object's openings together, or draw faces across this one by hand."
        }
        "RemovesEverything" => "That would delete every face. Delete the object instead.",
        "Invalid" => {
            "Hew couldn't make this change without damaging the object, so nothing changed. Please send the file with Help ▸ Report Bug."
        }
        "NotAFlatSheet" => {
            "Only flat panels can get a thickness this way. Close the openings of this shape instead."
        }
        "ThicknessTooSmall" => "That thickness is too small. Enter at least 0.001 mm.",
        "UnjoinedSeam" => {
            "Two faces in this panel meet without sharing an edge, so a thickness would leave a crack inside. Draw a line where they meet, then try again."
        }
        "RejoinNotPossible" => {
            "These pieces can't be joined into one solid. An opening may keep the result open, there may be only one piece, the pieces may sit in different groups, they may not fit together into one solid, or they may be in a group inside a component, which Hew can't rejoin yet. Use Rejoin to close each piece instead."
        }
        "ExplodeSessionOpen" => {
            "This component is already open for editing further out. Step back out to it (Escape) instead of opening it again — and close the editor before saving."
        }
        "ExplodeSessionNotOpen" => "No component is currently open for editing.",
        "ExplodeSessionPoseUnsupported" => {
            "This instance is scaled unevenly, so it can't be opened for direct editing. Even out its scale first."
        }
        "ExplodeSessionScope" => {
            "That isn't available while a group or component is open for editing. Close it first (Escape, or double-click outside), then try again."
        }
        "ExplodeSessionGroupedInstance" => {
            "This instance sits inside a group, so it opens in the in-context editing mode instead."
        }
        "ExplodeSessionNestedGroup" => {
            "This group is nested inside another one, so it can't be opened for editing directly. Enter its enclosing group first, then drill down to this one."
        }
        "NestedComponentInContext" => {
            "This nested component can't open for editing here — its placement is unevenly scaled or inside a group. Explode the instance, or make it unique, to edit its parts."
        }
        "EnterRefused" => "Hew couldn't open that for editing.",
        "NothingToUndo" => "Nothing to undo.",
        "NothingToRedo" => "Nothing to redo.",
        "InverseFailed" => {
            "This step couldn't be undone or redone safely, so the model was left unchanged. If this keeps happening, use Report Bug to capture the session."
        }
        "InverseDiverged" => {
            "Undo or redo produced a different result than expected, so the model was left unchanged. If this keeps happening, use Report Bug to capture the session."
        }
        "UnexpectedGestureState" => {
            "Finishing this step needed the drawing it just closed and couldn't find it, so nothing was placed and the model was left unchanged. If this keeps happening, use Report Bug to capture the session."
        }
        "TransactionHistoryDisturbed" => {
            "A connected tool undid history in the middle of its own batch, so the whole batch was discarded and the model was left unchanged."
        }
        "TransactionSessionUnbalanced" => {
            "A connected tool changed which group or component was open for editing without putting it back, so its whole batch was discarded and the model was left unchanged."
        }
        "TransactionGestureUnbalanced" => {
            "A connected tool left a drawing step unfinished at the end of its batch, so the whole batch was discarded and the model was left unchanged."
        }
        "CompoundTokenMismatch" => {
            "Hew lost track of a plugin's work in progress. Nothing was changed; if this keeps happening, use Report Bug."
        }
        "DocumentBusy" => {
            "A plugin is still working on this model. Wait for it to finish, or cancel it from the notice at the top of the window."
        }
        "UnknownTag" => "That tag doesn't exist in this model. Check the tag name and try again.",
        "InvalidAttrName" => {
            "Attribute names need both a namespace and a key. Give the attribute a non-empty name and try again."
        }
        "NonFiniteAttrValue" => {
            "Attribute numbers can't be NaN or infinity. Use a finite number and try again."
        }
        "AttrValueTooDeep" => {
            "This attribute value is nested too deeply to store. Flatten it and try again."
        }
        "UnknownAttr" => {
            "That attribute doesn't exist on this item, so there was nothing to remove."
        }
        "InvalidGeoReference" => {
            "That geo-location has a number that isn't finite or a unit size that isn't above zero, so it wasn't set. Fix the value and try again."
        }
        "NotAContainer" => "This file isn't a Hew document. Pick a .hew file saved by Hew.",
        "Incomplete" => {
            "This Hew document looks incomplete or damaged. It may not have finished downloading or copying, so get a fresh copy and open that."
        }
        "UnsupportedVersion" => {
            "This file needs a newer version of Hew than this one. Update Hew and try again."
        }
        "NewerNode" => "This needs Hew {since} or later to change. Update Hew to edit it.",
        "NewerNodeViaSharedShape" => {
            "This shape is also used by something from Hew {since}. Update Hew to change it."
        }
        "HistoryBracketOpen" => "Finish what you're doing first, then try again.",
        "MalformedManifest" => "This file is damaged and can't be opened.",
        "DanglingReference" => "This file is damaged and can't be opened.",
        "MissingAsset" => "This file is missing some of its data and can't be opened.",
        "Geometry" => "This file's geometry data is damaged and can't be opened.",
        "TooManyPlacements" => {
            "This file's nested components repeat past a million parts, which is more than Hew can open."
        }
        "NestingTooDeep" => {
            "This file nests components more than 64 levels deep, which is more than Hew can open."
        }
        "DegenerateVector" => {
            "That direction is too short to work with. Pick points further apart."
        }
        "DegeneratePlane" => {
            "Those points don't define a plane. Pick three points that aren't in a line."
        }
        "UnknownAnnotation" => {
            "That dimension or label is no longer there — the model changed since it was picked. Click it again."
        }
        "AnnotationHasNoAttrs" => {
            "A dimension or label can't carry attributes. Put them on the object it measures instead."
        }
        "DegenerateAnnotation" => {
            "That dimension or label doesn't have a usable placement — its two points are on top of each other, or the circle it measures has no size. Drag to points with more room between them, or a bigger circle, and try again."
        }
        "MismatchedAnnotationKind" => {
            "Hew tried to turn this dimension or label into a different kind of entity, which isn't allowed. If this keeps happening, use Report Bug."
        }
        "BadNodeKind" => {
            "Hew's own request to the model kernel named an object kind it doesn't recognize. If this keeps happening, use Report Bug."
        }
        "BadPoint" => {
            "Hew's own request to the model kernel carried a malformed point. If this keeps happening, use Report Bug."
        }
        "BadVec" => {
            "Hew's own request to the model kernel carried a malformed direction. If this keeps happening, use Report Bug."
        }
        "BadVector" => {
            "Hew's own request to the model kernel carried a malformed xyz value. If this keeps happening, use Report Bug."
        }
        "BadProjection" => {
            "Hew's own request to the model kernel named a camera projection it doesn't recognize. If this keeps happening, use Report Bug."
        }
        "BadCamera" => {
            "Hew's own request to the model kernel carried a malformed camera. If this keeps happening, use Report Bug."
        }
        "BadPose" => {
            "Hew's own request to the model kernel carried a malformed pose. If this keeps happening, use Report Bug."
        }
        "BadViewStyle" => {
            "Hew's own request to the model kernel carried a malformed view style. If this keeps happening, use Report Bug."
        }
        "BadDisplay" => {
            "Hew's own request to the model kernel carried malformed display settings. If this keeps happening, use Report Bug."
        }
        "BadPlane" => {
            "Hew's own request to the model kernel carried a malformed plane. If this keeps happening, use Report Bug."
        }
        "BadRadialKind" => {
            "Hew's own request to the model kernel asked for a dimension style it doesn't recognize. If this keeps happening, use Report Bug."
        }
        "BadAffine" => {
            "Hew's own request to the model kernel carried a malformed move, rotate, or scale. If this keeps happening, use Report Bug."
        }
        "BadOp" => {
            "Hew's own request to the model kernel asked for a combine style it doesn't recognize. If this keeps happening, use Report Bug."
        }
        "BadNodeList" => {
            "Hew's own request to the model kernel carried a malformed selection list. If this keeps happening, use Report Bug."
        }
        "BadLibraryMeta" => {
            "Hew's own request to the model kernel carried malformed library-item metadata. If this keeps happening, use Report Bug."
        }
        "BadLibrary" => {
            "Hew's own request to the model kernel carried a malformed Library listing. If this keeps happening, use Report Bug."
        }
        "UnknownLibraryItem" => {
            "That part's Library item is no longer in the Library, so it can't be updated."
        }
        "LoadFailed" => {
            "The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged."
        }
        "BadSelection" => {
            "Hew's own request to the model kernel carried a malformed selection. If this keeps happening, use Report Bug."
        }
        "BadCount" => {
            "Hew's own request to the model kernel asked for an invalid copy count. If this keeps happening, use Report Bug."
        }
        "BadFlip" => {
            "Hew's own request to the model kernel carried a malformed flip plane or copy choice. If this keeps happening, use Report Bug."
        }
        "BadAnchor" => {
            "Hew's own request to the model kernel carried a malformed snap point. If this keeps happening, use Report Bug."
        }
        "BadAxis" => {
            "Hew's own request to the model kernel named an axis it doesn't recognize. If this keeps happening, use Report Bug."
        }
        "BadFormat" => {
            "Hew's own request to the model kernel named an image format it doesn't recognize. If this keeps happening, use Report Bug."
        }
        "BadImagePlacement" => {
            "Hew's own request to the model kernel placed a picture on a plane it can't hold. If this keeps happening, use Report Bug."
        }
        "ImageUnreadable" => {
            "Hew can't read that picture. Save it as a PNG or JPEG and place it again."
        }
        "ImageTooLarge" => {
            "That picture is larger than 64 megapixels. Save a smaller copy of it and place that instead."
        }
        "ImageTooSmall" => {
            "That picture would be too small to place: each side needs to be at least 0.001 mm. Drag it out larger or type a bigger width."
        }
        "ImageTooBig" => {
            "That picture would be too big to place: each side can be at most 1,000,000 m. Drag it out smaller or type a smaller width."
        }
        "GRANT" => {
            "A plugin could not connect because its permissions were unreadable. Reinstall the plugin, or use Report Bug if this keeps happening."
        }
        "REGISTER" => {
            "A plugin's commands could not be added: its manifest declares a command Hew cannot accept. Update or reinstall the plugin."
        }
        "FORWARD" => {
            "A plugin command's answer could not be delivered. If this keeps happening, use Report Bug."
        }
        "SELECTION" => {
            "The selection could not be shared with a connected program. If this keeps happening, use Report Bug."
        }
        "ISOLATION" => {
            "What is isolated could not be shared with a connected program. If this keeps happening, use Report Bug."
        }
        "CONTEXT" => {
            "What is open for editing could not be shared with a connected program. If this keeps happening, use Report Bug."
        }
        "BadRenderMode" => {
            "The view mode must be shaded, xray or wireframe. If this keeps happening, use Report Bug."
        }
        "REPLAY" => {
            "This recorded session couldn't be replayed. If this keeps happening, use Report Bug."
        }
        "EmptySpec" => "Select the edges to fillet first.",
        "BlendNeedsSolid" => "Fillet needs a solid. This object has gaps.",
        "EdgeIsSmooth" => "That edge is already smooth.",
        "UnsupportedEdge" => "This edge can't be filleted yet.",
        "UnsupportedVertex" => "Can't blend this corner. Try these edges one at a time.",
        "RadiusTooLarge" => "That radius doesn't fit here. Try a smaller one.",
        "ProfileTooWide" => {
            "This profile is wider than the face it has to fit on. Try a smaller profile or a smaller size."
        }
        "ProfileNeedsConvexEdge" => "A cove needs an outside edge.",
        "BullnoseNeedsParallelSides" => "A bullnose needs two parallel edges of one face.",
        "InvalidProfile" => "This profile shape isn't valid. Redraw it as one open chain.",
        "UnknownProfile" => "That profile isn't built in. Pick one from the profile list.",
        "RenderFailed" => "Couldn't draw the preview picture. Try again.",
        "StopOutOfRange" => {
            "A stop or radius point has to sit on the edge, farther from its end than the radius."
        }
        "Obstructed" => "The fillet would cut into other geometry.",
        "SegmentsOutOfRange" => "Use between 2 and 96 segments.",
        "NonUniformInstance" => "Make this component unique, or reset its scale, to fillet it.",
        "BlendModified" => {
            "This fillet has been changed and can't be edited. It's ordinary geometry now."
        }
        "UnknownBlend" => "That face isn't part of a fillet.",
        "BlendDegenerate" => "That fillet didn't produce a valid solid. The model is unchanged.",
        "CornerNotBlendable" => "Only a corner where two straight lines meet can be rounded.",
        "CornerIsStraight" => "Those lines are in a straight line; there is no corner to round.",
        "CornerRadiusTooLarge" => "The radius is too large for this corner. Try a smaller radius.",
        "CornerLeavesFace" => {
            "The rounded corner would run off the face. Draw the shape farther inside the face, or use a smaller radius."
        }
        "DependentBlend" => {
            "A fillet that runs into this one can't be rebuilt after that change. Change or remove that fillet first."
        }
        "BadSpec" => {
            "Hew's own request to the model kernel carried a malformed shape or path. If this keeps happening, use Report Bug."
        }
        "TwistNeedsOpenPath" => "Twist and end scale need an open path.",
        "SelfIntersecting" => "The result would pass through itself.",
        "WallTooThick" => "The wall is too thick for this shape. Try a thinner wall.",
        "OpenProfile" => "Loft needs closed shapes. Close this one first.",
        "LoftProfileHasHole" => {
            "Loft needs shapes without holes. Shell the lofted solid to hollow it."
        }
        "LoftNeedsTwoProfiles" => "Loft needs at least two shapes, or one shape and a point.",
        "LoftTooManyRails" => "Loft takes at most two rails.",
        "RailMissesProfile" => {
            "Each rail must run through a matching corner or point on every shape you loft between, and two rails must line the shapes up the same way."
        }
        "AxisNotInProfilePlane" => {
            "The axis has to lie in the plane of the shape. Move the axis onto that plane."
        }
        "ProjectMisses" => "The shape doesn't land on this object. Aim it at a face.",
        "ProjectNeedsClosedShape" => "Project needs a closed shape. Close the drawing first.",
        "WouldSever" => {
            "That depth would cut the object apart. Use Push/Pull or Subtract to split it."
        }
        "UnsupportedShellCorner" => "Can't thicken this corner: its faces don't meet in one point.",
        "ShapeNeedsSolid" => "This needs a solid. This object has gaps.",
        "AmountOutOfRange" => "That amount is out of range.",
        "SmoothTooDense" => {
            "This shape is too dense for that Smooth level. Try a lower level, or simplify the shape first."
        }
        "PathTooShortForCount" => "The path is too short for that many copies.",
        "CreaseOnSoftEdge" => "Soft seams can't be creased.",
        "CreaseOnBoundary" => "An edge on an opening can't be creased.",
        "ShapeDegenerate" => "That change didn't produce a valid solid. The model is unchanged.",
        "ReshapeRedoDiverged" => "Couldn't redo this change. The model is unchanged.",
        "TooThinToDeform" => {
            "Part of this solid is too thin to deform at this size. Deform a shorter piece, or make the thin part thicker."
        }
        "PreviewTooLarge" => {
            "This object is too large to preview. Click or press Enter to apply it anyway."
        }
        "BlendFacesFlush" => {
            "The two surfaces meet smoothly here, with no edge between them, as two pipes of the same size do. There's nothing to round, chamfer, or cove there. Make one part a little larger or smaller."
        }
        "NothingToRemove" => "No degenerate faces found.",
        "NonPlanarInput" => "One of these objects has a face that isn't flat enough to combine.",
        "DegenerateInput" => {
            "One of these objects has a face with no area. Use Model Health ▸ Remove degenerate faces first."
        }
        "NothingToMend" => "Nothing to mend here: no nearby points, touching parts or small gaps.",
        "WeldDistanceOutOfRange" => {
            "That distance for merging points is out of range. Try a distance nearer the one first shown."
        }
        "WeldFoldsFaces" => {
            "Merging those points would fold faces onto each other. Turn on Separate parts that touch at a point too."
        }
        "WeldCollapsesObject" => {
            "Merging points that far apart would leave nothing. Try a smaller distance."
        }
        "FillCrossesFaces" => {
            "Filling this gap would cut through other faces, so it was left open."
        }
        "FillRimTooSmall" => "This gap is too small or thin to fill.",
        "StillOpen" => "Mend would leave this object open, so nothing was changed.",
        "FoldRemovalPinches" => {
            "Removing those overlaps would leave parts touching at one point. Turn on Separate parts that touch at a point too."
        }
        "WeldFlipsFaces" => {
            "Merging points that far apart would turn a thin face over onto its neighbor. Try a smaller distance."
        }
        "MendOpensObject" => {
            "Mend would leave this object more open than it is now, so nothing was changed. Try a smaller distance."
        }
        "WeldFlattensObject" => {
            "Merging points that far apart would press the sides of a thin part together. Try a smaller distance."
        }
        "BadMendPlan" => "Couldn't read those Mend settings.",
        "BadHistoryBudget" => "The undo memory limit has to be a size of zero or more.",
        "NonManifoldResult/sliver" => {
            "Pushing this shape would leave a sliver joined to the solid only along its edges. Push the small shape next to it as well, or erase the line between them."
        }
        _ => return None,
    })
}
