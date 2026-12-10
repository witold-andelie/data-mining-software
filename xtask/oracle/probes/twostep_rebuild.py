# Probe: TwoStep on generated data large enough that the CF tree is rebuilt. For each case saves
# the data (<case>.csv), the stream (<case>.str) and Modeler's model (<case>.xml) to the probe
# output directory; manifest.json names the build node of each stream.
# Run with `cargo xtask probe twostep_rebuild` (IBM SPSS Modeler, Jython 2.7, public API only).
import json
import java.lang.Exception
import modeler.api

OUT_DIR = @OUT_DIR@
ERRORS = (modeler.api.ModelerException, java.lang.Exception, Exception)
NL = chr(10)

taskrunner = modeler.script.session().getTaskRunner()
manifest = {"cases": [], "errors": []}


def message(exc):
    get = getattr(exc, "getMessage", None)
    if get is not None:
        return unicode(get())
    return unicode(exc)


class Random:
    def __init__(self, seed):
        self.state = seed

    def below(self, n):
        self.state = (self.state * 1103515245 + 12345) % 2147483648
        return (self.state >> 12) % n

    def unit(self):
        return self.below(100000) / 100000.0


def generate(seed, count, continuous, categorical=(), groups=0, integers=0):
    random = Random(seed)
    centers = [[random.unit() * 100 for j in range(continuous)] for g in range(groups)]
    header = ["x%d" % j for j in range(continuous)] + ["c%d" % j for j in range(len(categorical))]
    rows = []
    for i in range(count):
        group = random.below(groups) if groups else 0
        cells = []
        for j in range(continuous):
            if integers:
                cells.append("%d" % random.below(integers))
            elif groups:
                spread = (random.unit() + random.unit() + random.unit() - 1.5) * 25
                cells.append("%.5f" % (centers[group][j] + spread))
            else:
                scale = [1.0, 50.0, 0.02, 7.0, 300.0, 1.0][j % 6]
                cells.append("%.6f" % (random.unit() * scale))
        for levels in categorical:
            level = random.below(levels)
            if groups and random.below(3):
                level = group % levels
            cells.append("v%d" % level)
        rows.append(",".join(cells))
    return header, rows


def instantiate_node(stream, node):
    table = stream.createAt("table", "TempTable", 760, 360)
    stream.link(node, table)
    try:
        table.run([])
    finally:
        stream.delete(table)


def build_case(case_name, data, clusters, standardize=True):
    header, rows = data
    stream = None
    try:
        path = "%s/%s.csv" % (OUT_DIR, case_name)
        handle = open(path, "w")
        try:
            handle.write(NL.join([",".join(header)] + rows) + NL)
        finally:
            handle.close()
        stream = taskrunner.createStream(case_name, False, False)
        stream.setPropertyValue("decimal_places", 15)
        src = stream.createAt("variablefile", "data", 100, 100)
        src.setPropertyValue("full_filename", path)
        src.setPropertyValue("read_field_names", True)
        type_node = stream.createAt("type", "Type", 260, 100)
        stream.link(src, type_node)
        instantiate_node(stream, type_node)
        for name in header:
            kind = "Range"
            if name.startswith("c"):
                kind = "Set"
            type_node.setKeyedPropertyValue("type", name, kind)
            type_node.setKeyedPropertyValue("direction", name, "Input")
        instantiate_node(stream, type_node)
        node = stream.createAt("twostep", case_name, 460, 100)
        stream.link(type_node, node)
        node.setPropertyValue("use_model_name", True)
        node.setPropertyValue("model_name", case_name)
        node.setPropertyValue("custom_fields", True)
        node.setPropertyValue("inputs", header)
        node.setPropertyValue("standardize", standardize)
        if clusters:
            node.setPropertyValue("cluster_num_auto", False)
            node.setPropertyValue("num_clusters", clusters)
        else:
            node.setPropertyValue("cluster_num_auto", True)
        taskrunner.saveStreamToFile(stream, "%s/%s.str" % (OUT_DIR, case_name))
        node_id = node.getID()
        results = []
        node.run(results)
        taskrunner.exportModelToFile(results[0], "%s/%s.xml" % (OUT_DIR, case_name),
                                     modeler.api.FileFormat.XML)
        manifest["cases"].append({"case": case_name, "build_node": node_id})
    except ERRORS, e:
        manifest["errors"].append({"case": case_name, "message": message(e)})
    finally:
        if stream is not None:
            try:
                stream.clear()
            except ERRORS:
                pass


build_case("two600", generate(101, 600, 2), 5)
build_case("two1500", generate(202, 1500, 2), 3)
build_case("five2000", generate(303, 2000, 5), 4)
build_case("blobs3000", generate(404, 3000, 6, groups=5), 5)
build_case("one5000", generate(505, 5000, 1), 6)
build_case("mixed800", generate(606, 800, 3, (4,)), 4)
build_case("mixed2500", generate(707, 2500, 2, (3, 5), groups=3), 3)
build_case("auto1200", generate(808, 1200, 4, groups=4), 0)
build_case("auto4000", generate(909, 4000, 3, groups=6), 0)
build_case("integers2000", generate(111, 2000, 2, integers=60), 4)
build_case("three450", generate(222, 450, 3), 4)
build_case("categories1500", generate(333, 1500, 1, (6, 5, 4), groups=4), 4)
build_case("raw900", generate(444, 900, 3, groups=3), 4, False)
build_case("big20000", generate(555, 20000, 4, groups=5), 5)

handle = open(OUT_DIR + "/manifest.json", "w")
try:
    json.dump(manifest, handle, indent=2, sort_keys=True)
finally:
    handle.close()
