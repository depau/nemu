package eu.depau.nemu;

import android.text.Editable;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.TextView;

import java.io.IOException;

/** The page for a new phone. */
final class AddPhone extends Page {
    /** What was entered. It outlives the page, because the user can go to the skins meanwhile. */
    static final class Draft {
        String name, skin = Skin.BUILT_IN;
    }

    private final Draft draft;
    private final SkinList skins;

    AddPhone(MainActivity a, ViewGroup parent, Draft draft) {
        super(a, parent, "Add a phone", R.layout.add_phone);
        this.draft = draft;
        if (draft.name == null) draft.name = Device.freeName(a, Firmware.NAME);
        ((TextView) find(R.id.model)).setText(Firmware.NAME + ", " + Firmware.MODEL);
        find(R.id.add_firmware).setOnClickListener(v -> a.pick(MainActivity.ADD_FIRMWARE));
        ViewGroup field = find(R.id.name);
        EditText name = field.findViewById(R.id.text);
        ((TextView) field.findViewById(R.id.label)).setText("Name");
        field.findViewById(R.id.label).setBackgroundResource(R.color.surface);
        name.setText(draft.name);
        name.addTextChangedListener(new Typed() {
            @Override public void afterTextChanged(Editable e) {
                draft.name = e.toString();
                update();
            }
        });
        skins = new SkinList(find(R.id.skin_list), () -> draft.skin, this::choose,
            () -> a.showSkins(this::choose));
        skins.fill();
        find(R.id.add).setOnClickListener(v -> {
            try {
                Device.add(Device.make(a, draft.name.trim(), draft.skin));
                a.show(MainActivity.Place.HOME);
            } catch (IOException e) {
                problem("The phone was not added. " + Storage.reason(e));
            }
        });
        firmwareChanged("");
    }

    private void choose(String id) {
        draft.skin = id;
        skins.mark();
    }

    @Override void update() {
        find(R.id.add).setEnabled(Firmware.missing(activity).isEmpty() && !draft.name.trim().isEmpty());
    }

    @Override void firmwareChanged(String problems) {
        boolean ready = Firmware.missing(activity).isEmpty();
        Ui.status(find(R.id.firmware), ready ? R.drawable.ic_installed : R.drawable.ic_missing,
            ready ? R.color.primary : R.color.on_surface_variant,
            ready ? "Firmware " + Firmware.VERSION : "This model needs its firmware first.");
        Ui.show(find(R.id.add_firmware), !ready);
        problem(problems);
        update();
    }
}
