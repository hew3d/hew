// Script-facing copy for the refusals whose UI sentence names a mouse or
// screen action (design api-review-batch1, D9). Keyed like
// `refusal_copy.gen.rs` by the kernel's PascalCase name. Hand-written; the
// wording is held by `tests/refusal_wording.rs`.

/// The override sentence for kernel error `code`, or `None` when the UI copy
/// stands. Consulted by `refusal::from_document_error`,
/// `refusal::reference_explanation_for` and the compute refusal path only.
pub fn override_copy(code: &str) -> Option<&'static str> {
    Some(match code {
        "UnknownObject" => {
            "That object is no longer there. The model changed since its id was read. Query the model again and use a current id."
        }
        "UnknownFace" => {
            "That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one."
        }
        "UnknownEdge" => {
            "That edge is no longer there. The model changed since it was read. Query the model again and pick a current one."
        }
        "UnknownVertex" => {
            "That point is no longer there. The model changed since it was read. Query the model again and pick a current one."
        }
        "UnknownSketch" => {
            "That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id."
        }
        "UnknownRegion" => {
            "That profile is no longer there. The model changed since its id was read. Query the sketch's regions again and use a current id."
        }
        "UnknownIsland" => {
            "That shape is no longer there. The model changed since it was read. Query the sketch again and pick a current one."
        }
        "UnknownGroup" => {
            "That group is no longer there. The model changed since its id was read. Query the model again and use a current id."
        }
        "UnknownComponent" => {
            "That component is no longer there. The model changed since its id was read. Query the model again and use a current id."
        }
        "UnknownInstance" => {
            "That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id."
        }
        "UnknownGuide" => {
            "That guide is no longer there. The model changed since its id was read. Query the model again and use a current id."
        }
        "PointOffPlane" => {
            "That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face."
        }
        "DegenerateSegment" => "The line's two ends are the same point. Send two different points.",
        "DegenerateCurve" => "That circle or arc is too small to keep. Send a larger radius.",
        "UnknownCurve" => {
            "That curve is no longer there. The model changed since its id was read. Query the model again and use a current id."
        }
        "OffsetTooSmall" => {
            "That offset distance is too small to make a new boundary. Send a larger distance."
        }
        "SketchGestureAlreadyOpen" => {
            "The drawing commands got out of step, which no request can cause. The document is unchanged. Send the request again, and report it as a bug if it happens twice."
        }
        "SketchGestureNotOpen" => {
            "The drawing commands got out of step, which no request can cause. The document is unchanged. Send the request again, and report it as a bug if it happens twice."
        }
        "DegenerateGuide" => {
            "The guide needs a definite direction. Send a direction with length, or two points that are farther apart."
        }
        "DegenerateUvFrame" => {
            "That texture position isn't valid. Send a frame whose two directions both have length and are not parallel."
        }
        "BadUvFrame" => {
            "That texture position couldn't be read. Check the frame's numbers and send it again."
        }
        "DistanceTooSmall" => {
            "That distance is too small to build anything. Send a larger distance."
        }
        "EmptyPath" => {
            "Follow Me needs a path. Send the line, curve, or face edges to follow, with at least two points on an open path or three on a closed one."
        }
        "UnknownPathEdge" => {
            "That path line is no longer there. The model changed since it was read. Query the model again and send a current edge."
        }
        "PathTooShort" => "The cut needs at least two points. Send a start and an end.",
        "AmbiguousInstanceScale" => {
            "This instance is scaled unevenly across its axes, so one distance can't map onto it without ambiguity. Give the instance one scale on all three axes first, or make the change inside the component."
        }
        "ExplodeSessionOpen" => {
            "This component is already open for editing further out. Exit back to that level instead of entering it again, and exit every level before saving."
        }
        "ExplodeSessionScope" => {
            "That isn't available while a group or component is open for editing. Exit it first, then try again."
        }
        "UnknownAnnotation" => {
            "That dimension or label is no longer there. The model changed since its id was read. Query the model again and use a current id."
        }
        "DegenerateAnnotation" => {
            "That dimension or label doesn't have a usable placement. Its two points are the same, or the circle it measures has no size. Send two different points, or a circle with a radius."
        }
        "ImageTooSmall" => {
            "That picture would be too small to place: each side needs to be at least 0.001 mm. Send a bigger width."
        }
        "ImageTooBig" => {
            "That picture would be too big to place: each side can be at most 1,000,000 m. Send a smaller width."
        }
        "PreviewTooLarge" => {
            "This object is too large to preview. The operation itself has no such limit, so apply it without a preview."
        }
        "OrbitDuringWalkthrough" => {
            "The view can't be orbited while a walkthrough camera tool is in use."
        }
        "SameBasePoint" => {
            "The two points of the base line are the same. Send two different points."
        }
        _ => return None,
    })
}
