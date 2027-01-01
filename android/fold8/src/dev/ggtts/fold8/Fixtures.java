package dev.ggtts.fold8;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** Text-only interpretation benchmark. Playback timings use live-read-1 separately. */
public final class Fixtures {
    public static final String SCHEMA = "ggtts-cantonese-interpretation/1";

    public enum Emotion {
        neutral,
        sad,
        angry,
        fear,
        abstain
    }

    public enum Pace {
        slow,
        normal,
        fast
    }

    public enum Volume {
        quiet,
        normal,
        loud
    }

    private static final List<String> SPEAKERS =
            Collections.unmodifiableList(Arrays.asList("narrator", "阿明", "阿晴", "阿德"));

    private static void require(boolean ok, String reason) throws JSONException {
        if (!ok) throw new JSONException(reason);
    }

    private static List<String> strings(JSONArray array) throws JSONException {
        List<String> result = new ArrayList<>();
        for (int i = 0; i < array.length(); i++) {
            Object value = array.get(i);
            require(value instanceof String && !result.contains(value), "Invalid list entry");
            result.add((String) value);
        }
        require(!result.isEmpty(), "Empty list");
        return result;
    }

    // Only this type crosses the model adapter boundary. Gold values live in Key.
    public static final class Case {
        public final String id, context, target;

        private Case(JSONObject row) throws JSONException {
            id = row.getString("id");
            context = row.getString("context");
            target = row.getString("target");
            require(id.matches("[AB][0-9]{2}"), "Invalid case ID");
            require(
                    context.matches(".+[，。！？：；」]") && target.matches(".+[。！？」]"),
                    "Invalid clause boundary in " + id);
        }

        public JSONObject prompt() throws JSONException {
            return new JSONObject()
                    .put("context", context)
                    .put("target", target)
                    .put("speakers", new JSONArray(SPEAKERS));
        }
    }

    private static final class Key {
        final Case input;
        final List<String> speakers, emotions;
        final String split;

        Key(JSONObject row) throws JSONException {
            input = new Case(row);
            speakers = strings(row.getJSONArray("speakers"));
            emotions = strings(row.getJSONArray("emotions"));
            split = row.getString("split");
            require(SPEAKERS.containsAll(speakers), "Unknown speaker");
            for (String e : emotions) {
                require(e.matches("neutral|sad|angry|fear"), "Unknown gold emotion");
            }
            require(split.equals(input.id.startsWith("A") ? "tune" : "held"), "Wrong split");
            String record =
                    input.id
                            + "\n"
                            + row.getString("passage")
                            + "\n"
                            + split
                            + "\n"
                            + input.context
                            + "\n"
                            + input.target
                            + "\n"
                            + join(speakers)
                            + "\n"
                            + join(emotions);
            require(sha256(record).equals(row.getString("sha256")), "Hash mismatch " + input.id);
        }
    }

    private static String join(List<String> strings) {
        StringBuilder out = new StringBuilder();
        for (String item : strings) {
            if (out.length() > 0) out.append(' ');
            out.append(item);
        }
        return out.toString();
    }

    private static String sha256(String text) {
        try {
            byte[] bytes =
                    MessageDigest.getInstance("SHA-256")
                            .digest(text.getBytes(StandardCharsets.UTF_8));
            StringBuilder hex = new StringBuilder();
            for (byte b : bytes) {
                hex.append(Character.forDigit((b >>> 4) & 15, 16));
                hex.append(Character.forDigit(b & 15, 16));
            }
            return hex.toString();
        } catch (NoSuchAlgorithmException impossible) {
            throw new AssertionError(impossible);
        }
    }

    private final Map<String, Key> keys = new LinkedHashMap<>();
    private final List<String> smoke;

    private Fixtures(JSONObject doc) throws JSONException {
        require(SCHEMA.equals(doc.getString("schema")), "Wrong schema");
        require(strings(doc.getJSONArray("speakers")).equals(SPEAKERS), "Speaker set changed");
        smoke = strings(doc.getJSONArray("smoke"));
        Map<String, String> passages = new LinkedHashMap<>();
        JSONArray cases = doc.getJSONArray("cases");
        for (int i = 0; i < cases.length(); i++) {
            JSONObject row = cases.getJSONObject(i);
            Key key = new Key(row);
            require(keys.put(key.input.id, key) == null, "Duplicate ID " + key.input.id);
            String previous = passages.put(row.getString("passage"), key.split);
            require(previous == null || previous.equals(key.split), "Passage crosses splits");
        }
        for (String id : smoke) {
            require(keys.containsKey(id) && keys.get(id).split.equals("held"), "Invalid smoke ID");
        }
        require(cases(false).size() == 24 && tuningCases().size() == 8, "Incomplete v1 suite");
    }

    public static Fixtures parse(String json) throws JSONException {
        return new Fixtures(new JSONObject(json));
    }

    public List<Case> cases(boolean smokeOnly) {
        List<Case> inputs = new ArrayList<>();
        for (Key k : keys.values()) {
            if (k.split.equals("held") && (!smokeOnly || smoke.contains(k.input.id))) {
                inputs.add(k.input);
            }
        }
        return Collections.unmodifiableList(inputs);
    }

    public List<Case> tuningCases() {
        List<Case> inputs = new ArrayList<>();
        for (Key k : keys.values()) if (k.split.equals("tune")) inputs.add(k.input);
        return Collections.unmodifiableList(inputs);
    }

    public static final class Decision {
        public final String speaker, description;
        public final Emotion emotion;
        public final Double intensity, confidence;
        public final Pace pace;
        public final Volume volume;

        public Decision(
                String speaker,
                Emotion emotion,
                Double intensity,
                Double confidence,
                Pace pace,
                Volume volume,
                String description) {
            if ((speaker != null && !SPEAKERS.contains(speaker))
                    || emotion == null
                    || !unit(intensity)
                    || !unit(confidence)
                    || (description != null && !validDescription(description))) {
                throw new IllegalArgumentException("Invalid interpretation");
            }
            this.speaker = speaker;
            this.emotion = emotion;
            this.intensity = intensity;
            this.confidence = confidence;
            this.pace = pace;
            this.volume = volume;
            this.description = description;
        }

        private static boolean unit(Double value) {
            return value == null || (value >= 0 && value <= 1);
        }

        // Local serialization only. Do not export generated prose or speaker names.
        public JSONObject toJson() throws JSONException {
            return new JSONObject()
                    .put("speaker", speaker)
                    .put("emotion", emotion.name())
                    .put("intensity", intensity)
                    .put("confidence", confidence)
                    .put("pace", pace == null ? null : pace.name())
                    .put("volume", volume == null ? null : volume.name())
                    .put("description", description);
        }

        public static Decision fromJson(JSONObject object) throws JSONException {
            List<String> fields =
                    Arrays.asList(
                            "speaker",
                            "emotion",
                            "intensity",
                            "confidence",
                            "pace",
                            "volume",
                            "description");
            for (java.util.Iterator<String> it = object.keys(); it.hasNext(); ) {
                String name = it.next();
                require(fields.contains(name), "Unexpected decision field");
                if (object.isNull(name)) continue;
                boolean numeric = name.equals("intensity") || name.equals("confidence");
                require(
                        numeric
                                ? object.get(name) instanceof Number
                                : object.get(name) instanceof String,
                        "Incorrect decision field type");
            }
            return new Decision(
                    object.isNull("speaker") ? null : object.getString("speaker"),
                    Emotion.valueOf(object.getString("emotion")),
                    object.isNull("intensity") ? null : object.getDouble("intensity"),
                    object.isNull("confidence") ? null : object.getDouble("confidence"),
                    object.isNull("pace") ? null : Pace.valueOf(object.getString("pace")),
                    object.isNull("volume") ? null : Volume.valueOf(object.getString("volume")),
                    object.isNull("description") ? null : object.getString("description"));
        }
    }

    private static final Pattern FORBIDDEN =
            Pattern.compile("[\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}<>\\[\\]{}]");

    public static boolean validDescription(String text) {
        return text != null
                && !text.trim().isEmpty()
                && text.codePointCount(0, text.length()) <= 80
                && !FORBIDDEN.matcher(text).find();
    }

    /**
     * Evaluate raw description requests before invalid outputs are dropped by Decision. A missing
     * result counts as a failed request. No text is copied to the metrics.
     */
    public static JSONObject scoreDescriptions(List<?> raw) throws JSONException {
        int formatted = 0, compliant = 0;
        for (Object value : raw) {
            if (value instanceof String && !((String) value).trim().isEmpty()) {
                formatted++;
                if (validDescription((String) value)) compliant++;
            }
        }
        return new JSONObject()
                .put("requests", raw.size())
                .put("formatted", formatted)
                .put("compliant", compliant)
                .put("format_rate", ratio(formatted, raw.size()))
                .put("compliance_rate", ratio(compliant, raw.size()));
    }

    // Match only a direct attribution immediately before a quotation. No sticky state.
    private static final Pattern CUE =
            Pattern.compile("(?:^|[，。！？；」])(阿明|阿晴|阿德)(怒喝|哭住講|驚到震住講|細聲講|話|答|講)：$");

    public static Decision neutralControl(Case row) {
        return control(row, false);
    }

    public static Decision ruleControl(Case row) {
        return control(row, true);
    }

    private static Decision control(Case row, boolean useCues) {
        Emotion emotion = Emotion.neutral;
        String speaker = "narrator";
        if (row.target.startsWith("「")) {
            Matcher match = CUE.matcher(row.context);
            speaker = match.find() ? match.group(1) : null;
            if (useCues && speaker != null) {
                switch (match.group(2)) {
                    case "怒喝":
                        emotion = Emotion.angry;
                        break;
                    case "哭住講":
                        emotion = Emotion.sad;
                        break;
                    case "驚到震住講":
                        emotion = Emotion.fear;
                        break;
                }
            }
        }
        return new Decision(speaker, emotion, null, null, null, null, null);
    }

    private static Object ratio(int n, int d) {
        return d == 0 ? JSONObject.NULL : (Object) ((double) n / d);
    }

    /** Counts only the submitted rows. Report total and split so partial runs stay identifiable. */
    public JSONObject score(Map<String, Decision> answers) throws JSONException {
        Emotion[] labels = Emotion.values();
        int classes = Emotion.abstain.ordinal();
        int[][] counts = new int[classes][labels.length];
        int covered = 0, speakerHits = 0, falsePositives = 0, neutral = 0;
        int ambiguous = 0, accepted = 0;
        String split = null;
        for (Map.Entry<String, Decision> answer : answers.entrySet()) {
            Key key = keys.get(answer.getKey());
            Decision d = answer.getValue();
            require(key != null && d != null, "Unknown or missing answer");
            require(split == null || key.split.equals(split), "Cannot combine tune and held-out");
            split = key.split;
            if (key.speakers.contains(d.speaker)) speakerHits++;
            if (d.emotion != Emotion.abstain) covered++;
            if (key.emotions.size() > 1) {
                ambiguous++;
                if (key.emotions.contains(d.emotion.name())) accepted++;
                continue;
            }
            Emotion gold = Emotion.valueOf(key.emotions.get(0));
            counts[gold.ordinal()][d.emotion.ordinal()]++;
            if (gold == Emotion.neutral) {
                neutral++;
                if (d.emotion != Emotion.neutral && d.emotion != Emotion.abstain) falsePositives++;
            }
        }

        JSONObject matrix = new JSONObject();
        double sum = 0;
        int defined = 0;
        for (int i = 0; i < classes; i++) {
            int support = 0, predicted = 0;
            JSONObject row = new JSONObject();
            for (int j = 0; j < labels.length; j++) {
                row.put(labels[j].name(), counts[i][j]);
                support += counts[i][j];
                if (j < classes) predicted += counts[j][i];
            }
            matrix.put(labels[i].name(), row);
            if (support + predicted > 0) {
                sum += 2.0 * counts[i][i] / (support + predicted);
                defined++;
            }
        }
        int total = answers.size();
        return new JSONObject()
                .put("split", split)
                .put("total", total)
                .put("confusion", matrix)
                .put("macro_f1", defined == 0 ? JSONObject.NULL : sum / defined)
                .put("abstained", total - covered)
                .put("coverage", ratio(covered, total))
                .put("speaker_correct", speakerHits)
                .put("speaker_accuracy", ratio(speakerHits, total))
                .put("neutral_total", neutral)
                .put("false_interventions", falsePositives)
                .put("false_intervention_rate", ratio(falsePositives, neutral))
                .put("ambiguous_total", ambiguous)
                .put("ambiguous_accepted", accepted)
                .put("ambiguous_agreement", ratio(accepted, ambiguous));
    }
}
