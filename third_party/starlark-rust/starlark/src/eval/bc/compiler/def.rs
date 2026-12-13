/*
 * Copyright 2019 The Starlark in Rust Authors.
 * Copyright (c) Facebook, Inc. and its affiliates.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     https://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Compile def.

use starlark_syntax::slice_vec_ext::SliceExt;

use crate::eval::bc::instr_impl::InstrDef;
use crate::eval::bc::instr_impl::InstrDefData;
use crate::eval::bc::instr_impl::InstrJavaCheckDefault; // BLAZE PATCH 0098
use crate::eval::bc::stack_ptr::BcSlotOut;
use crate::eval::bc::writer::BcWriter;
use crate::eval::compiler::def::DefCompiled;
use crate::eval::compiler::def::ParametersCompiled;
use crate::eval::runtime::frame_span::FrameSpan;

impl DefCompiled {
    pub(crate) fn mark_definitely_assigned_after(&self, bc: &mut BcWriter) {
        // TODO(nga): argument default values and types can be used
        //   to mark variables definitely assigned.
        let _ = bc;
    }

    pub(crate) fn write_bc(&self, span: FrameSpan, target: BcSlotOut, bc: &mut BcWriter) {
        let DefCompiled {
            function_name,
            params,
            return_type,
            info,
        } = self;
        let function_name = function_name.clone();

        let ParametersCompiled {
            params: param_list,
            indices,
        } = params;

        let how_many_slots_we_need = params.count_exprs();

        // BLAZE PATCH 0098: with Java's static type, each default is checked right after it is
        // evaluated (Java `Eval.newFunction`); its Java position counts the parameters that are
        // not `*args`/`**kwargs`.
        let java_typed = info.java_function_type.is_some(); // BLAZE PATCH 0098
        let mut java_index = 0u32; // BLAZE PATCH 0098

        bc.alloc_slots(how_many_slots_we_need, |slots, bc| {
            let mut slots_i = slots.iter();
            let mut value_count = 0;
            let params = param_list.map(|p| {
                let java_param = (!p.node.is_star_or_star_star()).then(|| { // BLAZE PATCH 0098
                    java_index += 1; // BLAZE PATCH 0098
                    (java_index - 1, p.node.name_ty().0.name.clone()) // BLAZE PATCH 0098
                }); // BLAZE PATCH 0098
                p.map(|p| {
                    p.map_expr(|e| {
                        let slot = slots_i.next().unwrap(); // BLAZE PATCH 0098
                        e.write_bc(slot.to_out(), bc); // BLAZE PATCH 0098
                        if let (true, Some((index, name))) = (java_typed, &java_param) { // BLAZE PATCH 0098
                            bc.write_instr::<InstrJavaCheckDefault>( // BLAZE PATCH 0098
                                span, // BLAZE PATCH 0098
                                (slot.to_in(), *info, *index, name.clone()), // BLAZE PATCH 0098
                            ); // BLAZE PATCH 0098
                        } // BLAZE PATCH 0098
                        value_count += 1;
                        value_count - 1
                    })
                })
            });

            let params = ParametersCompiled {
                params,
                indices: *indices,
            };
            let instr_def_data = InstrDefData {
                function_name,
                params,
                return_type: *return_type,
                info: *info,
            };

            assert!(slots_i.next().is_none());

            bc.write_instr::<InstrDef>(span, (slots.to_in(), instr_def_data, target));
        })
    }
}
