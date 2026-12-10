# Probe: node settings that a hand-built course stream used and the reimplementation rejected or
# got wrong: custom N-tiles (Binning), `undef` as a Set derive default, the Analysis performance
# evaluation table, and ROC charts (Evaluation). All data is made up here.
# Writes corpus/stream_gaps/. Run with `cargo xtask probe course_stream_gaps`
# (IBM SPSS Modeler, Jython 2.7, public API only).
import json
import java.io.File
import java.lang.Exception
import modeler.api

OUT_DIR = @OUT_DIR@
DIR = "D:/data-mining-software/corpus/stream_gaps"
ERRORS = (modeler.api.ModelerException, java.lang.Exception, Exception)
NL = chr(10)

taskrunner = modeler.script.session().getTaskRunner()
manifest = {"saved": [], "errors": [], "cases": []}


def message(exc):
    get = getattr(exc, "getMessage", None)
    if get is not None:
        return unicode(get())
    return unicode(exc)


def ensure_clean_dir(path):
    d = java.io.File(path)
    if d.exists():
        children = d.listFiles()
        if children is not None:
            for child in children:
                if child.isFile():
                    child.delete()
    else:
        d.mkdirs()


def write_csv(file_name, header, rows):
    handle = open("%s/%s" % (DIR, file_name), "w")
    try:
        handle.write(header + NL + NL.join(rows) + NL)
    finally:
        handle.close()
    manifest["saved"].append(file_name)


def repeated(specs):
    rows = []
    for text, count in specs:
        rows.extend([text] * count)
    return rows


# Set target with four categories: `d` is never predicted, and `c` is predicted less accurately
# than guessing (1 of 4 right against 6 of 22 records).
PAIRS = [("a,a", 5), ("a,b", 1), ("a,c", 3), ("b,b", 5), ("c,c", 1), ("c,a", 5), ("d,a", 2)]


def class_rows(with_part):
    rows = []
    for index, pair in enumerate(repeated(PAIRS)):
        confidence = ["0.9", "0.75", "0.5"][index % 3]
        row = "%d,%s,%s" % (index + 1, pair, confidence)
        if with_part:
            row += ["," + "1_Training", "," + "2_Testing"][index % 2]
        rows.append(row)
    return rows


# Flag target with a score that ties inside and across the two predicted classes. All
# confidences are dyadic, so `1 - confidence` is exact.
SCORED = [("T,T,0.9375", 4), ("F,T,0.9375", 1), ("T,T,0.75", 3), ("F,T,0.75", 1),
          ("T,T,0.625", 1), ("F,F,0.625", 2), ("T,F,0.625", 1), ("F,F,0.75", 3),
          ("T,F,0.875", 1), ("F,F,0.875", 4), ("F,F,0.9375", 5), ("T,T,0.5", 1)]


def roc_rows():
    return ["%d,%s" % (i + 1, row) for i, row in enumerate(repeated(SCORED))]


def roc2_rows():
    rows = []
    for index, row in enumerate(repeated(SCORED)):
        second = ["T,0.8125", "F,0.5625", "F,0.9375", "T,0.6875", "F,0.8125"][index % 5]
        rows.append("%d,%s,%s" % (index + 1, row, second))
    return rows


def roc_part_rows():
    return [row + ["," + "1_Training", "," + "2_Testing", "," + "2_Testing"][i % 3]
            for i, row in enumerate(roc_rows())]


X_VALUES = ["3", "1", "4", "1", "5", "9", "2", "6", "5", "3", "5", "8", "9", "7", "9", "3",
            "", "2", "3", "8", "4", "6"]


def instantiate_node(stream, node):
    table = stream.createAt("table", "TempTable", 760, 360)
    stream.link(node, table)
    try:
        table.run([])
    finally:
        stream.delete(table)


def build_case(case_name, csv_name, schema, node_type, props, table_after=False):
    stream = None
    stage = "stream"
    try:
        stream = taskrunner.createStream(case_name, False, False)
        stream.setPropertyValue("decimal_places", 15)
        src = stream.createAt("variablefile", csv_name, 100, 100)
        src.setPropertyValue("full_filename", "%s/%s" % (DIR, csv_name))
        src.setPropertyValue("read_field_names", True)
        type_node = stream.createAt("type", "Type", 250, 100)
        stream.link(src, type_node)
        instantiate_node(stream, type_node)
        for field_name, measure, direction in schema:
            type_node.setKeyedPropertyValue("type", field_name, measure)
            type_node.setKeyedPropertyValue("direction", field_name, direction)
        instantiate_node(stream, type_node)
        stage = "configure"
        node = stream.createAt(node_type, case_name, 420, 100)
        stream.link(type_node, node)
        for item in props:
            if len(item) == 3:
                node.setKeyedPropertyValue(item[0], item[1], item[2])
            else:
                node.setPropertyValue(item[0], item[1])
        stage = "run"
        if table_after:
            table = stream.createAt("table", "Table", 560, 100)
            stream.link(node, table)
            table.run([])
        else:
            node.run([])
        file_name = "%s.str" % case_name
        taskrunner.saveStreamToFile(stream, "%s/%s" % (DIR, file_name))
        manifest["saved"].append(file_name)
        manifest["cases"].append({"case": case_name, "file": file_name, "node_type": node_type,
                                  "properties": [list(item) for item in props]})
    except ERRORS, e:
        manifest["errors"].append({"case": case_name, "stage": stage, "message": message(e)})
    finally:
        if stream is not None:
            try:
                stream.clear()
            except ERRORS:
                pass


ensure_clean_dir(DIR)

write_csv("classes.csv", "id,y,$R-y,$RC-y", class_rows(False))
write_csv("classes_part.csv", "id,y,$R-y,$RC-y,Partition", class_rows(True))
write_csv("roc.csv", "id,y,$R-y,$RC-y", roc_rows())
write_csv("roc2.csv", "id,y,$R-y,$RC-y,$R1-y,$RC1-y", roc2_rows())
write_csv("roc_part.csv", "id,y,$R-y,$RC-y,Partition", roc_part_rows())
write_csv("numbers.csv", "id,x", ["%d,%s" % (i + 1, x) for i, x in enumerate(X_VALUES)])

CLASSES = [("id", "Range", "None"), ("y", "Set", "Target")]
CLASSES_PART = CLASSES + [("Partition", "Set", "Partition")]
FLAG = [("id", "Range", "None"), ("y", "Flag", "Target")]
FLAG_PART = FLAG + [("Partition", "Set", "Partition")]
NUMBERS = [("id", "Range", "None"), ("x", "Range", "Input")]

ANALYSIS = [("field_detection_method", "Name"), ("performance", True)]
build_case("analysis_performance", "classes.csv", CLASSES, "analysis", ANALYSIS)
build_case("analysis_performance_all", "classes.csv", CLASSES, "analysis",
           ANALYSIS + [("coincidence", True), ("confidence", True)])
build_case("analysis_performance_partition", "classes_part.csv", CLASSES_PART, "analysis",
           ANALYSIS + [("coincidence", True)])

ROC = [("field_detection_method", "Name"), ("chart_type", "ROC")]
build_case("evaluation_roc", "roc.csv", FLAG, "evaluation", ROC)
build_case("evaluation_roc_two_models", "roc2.csv", FLAG, "evaluation", ROC)
build_case("evaluation_roc_partition", "roc_part.csv", FLAG_PART, "evaluation", ROC)

TILES = [("fields", ["x"]), ("method", "EqualCount"), ("tile10", False)]
build_case("bin_custom_tile", "numbers.csv", NUMBERS, "binning",
           TILES + [("use_custom_tile", True), ("custom_tile", 3)], True)
build_case("bin_custom_tile_after_quartile", "numbers.csv", NUMBERS, "binning",
           TILES + [("tile4", True), ("use_custom_tile", True), ("custom_tile", 7),
                    ("tied_values_method", "Current")], True)
build_case("bin_custom_tile_prefix", "numbers.csv", NUMBERS, "binning",
           TILES + [("use_custom_tile", True), ("custom_tile", 5),
                    ("custom_tile_name_extension", "ct_"), ("custom_tile_add_as", "Prefix")],
           True)

build_case("derive_set_default_undef", "numbers.csv", NUMBERS, "derive",
           [("new_name", "band"), ("result_type", "Set"), ("set_default", "undef"),
            ("set_value_cond", "1", "x < 3"), ("set_value_cond", "2", "x >= 3 and x < 6")],
           True)

handle = open(OUT_DIR + "/manifest.json", "w")
try:
    json.dump(manifest, handle, indent=2, sort_keys=True)
finally:
    handle.close()
