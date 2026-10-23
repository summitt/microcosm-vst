// ==== FUN_080df7be @ 080df7be ====

void FUN_080df7be(int param_1,float param_2)

{
  int iVar1;
  uint uVar2;
  float fVar3;
  undefined4 uVar4;
  int iVar5;
  bool bVar6;
  
  iVar1 = DAT_08004110;
  if (DAT_0800d0dc == '\0') {
    switch(param_1) {
    case 1:
      *(char *)(DAT_08004110 + 0x11) = (char)param_1;
      FUN_080d7c30(&DAT_0800cdbc,*(undefined2 *)(iVar1 + 0x1c));
      break;
    case 2:
      FUN_080db20c(&DAT_0800cdbc,param_2);
      break;
    case 3:
      iVar1 = FUN_080d593c(&DAT_0800cdbc);
      if (iVar1 == 0) {
        uVar2 = (uint)*(ushort *)(DAT_08004100 + 0x1c);
        uVar2 = (uint)(5 < uVar2) * 5 + (uVar2 < 6) * uVar2;
        if ((uVar2 != DAT_0800d0be) || (*(char *)(DAT_08004100 + 0x10) == '\x01')) {
          FUN_080da472(&DAT_0800cdbc,uVar2 & 0xff,*(undefined1 *)(DAT_08004100 + 0x10));
        }
      }
      else if (iVar1 == 1) {
        FUN_080d53c8(&DAT_0800cdbc,0xada992);
        if (DAT_0800d0c0 != 0x3f800000) {
          FUN_080da472(&DAT_0800cdbc,2,*(undefined1 *)(DAT_08004100 + 0x10));
        }
        iVar1 = FUN_080d5ec2(*(undefined2 *)(DAT_08004100 + 0x1c));
        if ((iVar1 != DAT_11802db4) || (*(char *)(DAT_08004100 + 0x10) == '\x01')) {
          FUN_080da01e(&DAT_0800cdbc,iVar1,3);
          DAT_11802db4 = iVar1;
        }
      }
      break;
    case 5:
      fVar3 = f_mul(1.2,param_2);
      fVar3 = f_sub(fVar3,0.1);
      if (fVar3 != -0.0 && (int)fVar3 < -0x7fffff) {
        fVar3 = 0.0;
      }
      bVar6 = f_lt(1.0,fVar3);
      if (bVar6) {
        fVar3 = 1.0;
      }
      uVar2 = FUN_080e2b04(0x20,fVar3);
      fVar3 = u2f(uVar2);
      fVar3 = f_mul(fVar3,0.03125);
      FUN_11a01f4a(&DAT_08004780,fVar3);
      break;
    case 6:
      fVar3 = f_mul(1.2,param_2);
      fVar3 = f_sub(fVar3,0.1);
      if (fVar3 != -0.0 && (int)fVar3 < -0x7fffff) {
        fVar3 = 0.0;
      }
      bVar6 = f_lt(1.0,fVar3);
      if (bVar6) {
        fVar3 = 1.0;
      }
      fVar3 = f_sub(1.0,fVar3);
      FUN_11a01e82(&DAT_08004780,fVar3);
      break;
    case 7:
      fVar3 = f_mul(param_2,1.2);
      fVar3 = f_sub(fVar3,0.1);
      if (fVar3 != -0.0 && (int)fVar3 < -0x7fffff) {
        fVar3 = 0.0;
      }
      bVar6 = f_lt(1.0,fVar3);
      if (bVar6) {
        fVar3 = 1.0;
      }
      FUN_11a0179a(&DAT_08004780,fVar3);
    }
  }
  else {
    FUN_080d5d8e(&DAT_0800cdbc,(&DAT_0800d860)[param_1]);
    switch(param_1) {
    case 1:
      FUN_080db556(&DAT_0800cdbc,*(undefined4 *)(DAT_08004110 + 0xc));
      break;
    case 2:
      FUN_080db4d0(&DAT_0800cdbc,*(undefined4 *)(DAT_08004108 + 0xc));
      break;
    case 3:
      if ((DAT_0800c7ae == '\0') && (DAT_0800c7af == '\0')) {
        iVar1 = FUN_080d593c(&DAT_0800cdbc);
        if (iVar1 == 0) {
          uVar4 = FUN_080e2b04(5,*(undefined4 *)(DAT_08004100 + 0xc));
          switch(uVar4) {
          case 0:
            FUN_080d8070(&DAT_0800cdbc,0x3e800000);
            break;
          case 1:
            FUN_080d8070(&DAT_0800cdbc,0x3f000000);
            break;
          case 2:
            FUN_080d8070(&DAT_0800cdbc,0x3f800000);
            break;
          case 3:
            FUN_080d8070(&DAT_0800cdbc,0x40000000);
            break;
          case 4:
            FUN_080d8070(&DAT_0800cdbc,0x40800000);
            break;
          case 5:
            FUN_080d8070(&DAT_0800cdbc,0x40800000);
          }
        }
        else if (iVar1 == 1) {
          fVar3 = *(float *)(DAT_08004100 + 0xc);
          bVar6 = f_lt(fVar3,0.5);
          if (bVar6) {
            bVar6 = f_lt(0.05,fVar3);
            if (bVar6) {
              fVar3 = f_sub(fVar3,0.05);
              fVar3 = f_mul(fVar3,0.75);
              fVar3 = f_div(fVar3,0.45);
              fVar3 = f_add(fVar3,0.25);
              FUN_080d8070(&DAT_0800cdbc,fVar3);
            }
            else {
              FUN_080d8070(&DAT_0800cdbc,0x3e800000);
            }
          }
          else {
            bVar6 = f_lt(0.5,fVar3);
            if ((bVar6) && (bVar6 = f_lt(fVar3,0.65), bVar6)) {
              FUN_080d8070(&DAT_0800cdbc,0x3f800000);
            }
            else {
              bVar6 = f_gt(fVar3,0.65);
              if (bVar6) {
                bVar6 = f_lt(fVar3,0.85);
                if (bVar6) {
                  fVar3 = f_sub(fVar3,0.65);
                  fVar3 = f_mul(fVar3,3.0);
                  fVar3 = f_div(fVar3,0.20000005);
                  fVar3 = f_add(fVar3,1.0);
                  FUN_080d8070(&DAT_0800cdbc,fVar3);
                }
                else {
                  FUN_080d8070(&DAT_0800cdbc,0x40800000);
                }
              }
            }
          }
        }
      }
      else {
        FUN_080d8070(&DAT_0800cdbc,0x42f60000);
      }
      break;
    case 4:
      fVar3 = f_mul(1.2,*(float *)(DAT_08004104 + 0xc));
      fVar3 = f_sub(fVar3,0.1);
      if (fVar3 != -0.0 && (int)fVar3 < -0x7fffff) {
        fVar3 = 0.0;
      }
      bVar6 = f_lt(1.0,fVar3);
      if (bVar6) {
        fVar3 = 1.0;
      }
      FUN_080d55aa(&DAT_0800cdbc,fVar3);
      break;
    case 5:
      fVar3 = f_mul(4.0,*(float *)(DAT_08004114 + 0xc));
      iVar5 = f2i(fVar3);
      iVar1 = 0;
      if (-1 < iVar5) {
        iVar1 = (uint)(3 < iVar5) * 3 + (uint)(iVar5 < 4) * iVar5;
      }
                    /* WARNING: Could not recover jumptable at 0x080dfca6. Too many branches */
                    /* WARNING: Treating indirect jump as call */
      (*(code *)(&PTR_LAB_11901584)[iVar1])(0);
      return;
    case 6:
      FUN_080db5ea(&DAT_0800cdbc,*(undefined4 *)(DAT_0800410c + 0xc));
      break;
    case 7:
      FUN_080d7f0a(&DAT_0800cdbc,*(undefined4 *)(DAT_08004118 + 0xc));
    }
  }
  return;
}



